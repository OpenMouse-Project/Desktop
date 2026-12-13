/**
 * OpenMouse Marketplace Worker (Cloudflare Workers + R2)
 *
 * Public endpoints:
 *   GET  /index.json                       - Published Marketplace catalog (themes + plugins)
 *   GET  /themes/<id>.css                  - Published CSS theme file
 *   GET  /plugins/<id>/bundle.json         - Published community plugin bundle (manifest + script)
 *   GET  /auth/discord/start               - Starts Desktop Discord OAuth2 login
 *   GET  /auth/discord/callback            - Completes Discord OAuth2 and redirects to localhost
 *
 * Authenticated (Discord session token) endpoints:
 *   POST /api/themes/submit                - Direct in-app theme submission
 *   POST /api/plugins/submit               - Direct in-app community plugin submission
 *
 * Admin endpoints (Authorization: Bearer <ADMIN_TOKEN>):
 *   POST   /api/admin/themes/<id>/verify   - Toggle "Verified by OpenMouse"
 *   POST   /api/admin/themes/<id>/approve  - Publish a pending theme submission
 *   DELETE /api/admin/themes/<id>          - Remove a theme from the catalog
 *   POST   /api/admin/plugins/<id>/verify  - Toggle "Verified by OpenMouse" on a plugin
 *   POST   /api/admin/plugins/<id>/approve - Publish a pending plugin submission
 *   DELETE /api/admin/plugins/<id>         - Remove a plugin from the catalog
 *   POST   /api/admin/users/<id>/ban       - Ban a Discord user id from submitting
 */

const MAX_CSS_BYTES = 64 * 1024;
const MAX_PLUGIN_SCRIPT_BYTES = 256 * 1024;
const RESERVED_PLUGIN_IDS = new Set(["obs-overlay", "discord-rpc"]);
const ALLOWED_PERMISSIONS = new Set([
  "device-read",
  "game-read",
  "local-http",
  "discord-ipc",
  "notifications",
]);
const INDEX_KEY = "index.json";
const BANNED_KEY = "banned.json";
const TOKEN_TTL_SEC = 60 * 60 * 24 * 30; // 30 days
const MAX_UPLOADS_PER_HOUR = 5;

const CORS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, DELETE, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type, Authorization",
};

function json(body, status = 200, extraHeaders = {}) {
  return new Response(JSON.stringify(body, null, 2), {
    status,
    headers: { "Content-Type": "application/json; charset=utf-8", ...CORS, ...extraHeaders },
  });
}

function html(body, status = 200) {
  return new Response(body, {
    status,
    headers: { "Content-Type": "text/html; charset=utf-8" },
  });
}

function base64UrlEncode(bytes) {
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
}

function base64UrlDecode(str) {
  const padded = str.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - (str.length % 4)) % 4);
  const binary = atob(padded);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

async function hmacKey(secret) {
  return crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign", "verify"],
  );
}

async function signToken(payload, secret) {
  const encoded = base64UrlEncode(new TextEncoder().encode(JSON.stringify(payload)));
  const key = await hmacKey(secret);
  const sig = new Uint8Array(await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(encoded)));
  return `${encoded}.${base64UrlEncode(sig)}`;
}

async function verifyToken(token, secret) {
  const parts = String(token || "").split(".");
  if (parts.length !== 2) return null;
  const [encoded, sigB64] = parts;
  try {
    const key = await hmacKey(secret);
    const sig = base64UrlDecode(sigB64);
    const ok = await crypto.subtle.verify("HMAC", key, sig, new TextEncoder().encode(encoded));
    if (!ok) return null;
    const payload = JSON.parse(new TextDecoder().decode(base64UrlDecode(encoded)));
    if (typeof payload.exp === "number" && Math.floor(Date.now() / 1000) > payload.exp) {
      return null;
    }
    return payload;
  } catch {
    return null;
  }
}

function sanitizeId(raw) {
  return String(raw || "")
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
}

function parseCssVariables(css) {
  let stripped = "";
  let quote = null;
  let escaped = false;
  for (let i = 0; i < css.length; i++) {
    const c = css[i];
    if (quote) {
      stripped += c;
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === quote) quote = null;
      continue;
    }
    if (c === "\\" && i + 1 < css.length) {
      stripped += c + css[i + 1];
      i += 1;
      continue;
    }
    if (c === "/" && css[i + 1] === "*") {
      i += 2;
      while (i + 1 < css.length && !(css[i] === "*" && css[i + 1] === "/")) i++;
      i += 1;
      continue;
    }
    if (c === '"' || c === "'") quote = c;
    stripped += c;
  }

  const segments = [];
  let current = "";
  quote = null;
  escaped = false;
  for (let i = 0; i < stripped.length; i++) {
    const c = stripped[i];
    if (quote) {
      current += c;
      if (escaped) escaped = false;
      else if (c === "\\") escaped = true;
      else if (c === quote) quote = null;
      continue;
    }
    if (c === "\\" && i + 1 < stripped.length) {
      current += c + stripped[i + 1];
      i += 1;
    } else if (c === '"' || c === "'") {
      quote = c;
      current += c;
    } else if (c === ";" || c === "{" || c === "}") {
      if (current.trim()) segments.push(current);
      current = "";
    } else {
      current += c;
    }
  }
  if (current.trim()) segments.push(current);

  const vars = {};
  for (const segment of segments) {
    const trimmed = segment.trim();
    if (!trimmed.startsWith("--")) continue;
    const colon = trimmed.indexOf(":");
    if (colon === -1) continue;
    const key = trimmed.slice(2, colon).trim().toLowerCase().replace(/^om-/, "");
    const value = trimmed.slice(colon + 1).trim().replace(/!important$/i, "").trim();
    if (key && value) vars[key] = value;
  }
  return vars;
}

function isValidCssColor(v) {
  if (!v) return false;
  return (
    /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(v) ||
    /^rgba?\(\s*[\d.\s,/%]+\)$/i.test(v) ||
    /^hsla?\(\s*[\d.\s,/%deg]+\)$/i.test(v)
  );
}

function extractSwatches(vars, isLight) {
  const defaults = isLight
    ? ["#f7f7f4", "#efefe9", "#e4e4df", "#2f9e5a", "#141414"]
    : ["#0d0d0f", "#0d0d0f", "#1c1c20", "#5dde89", "#f7f7f7"];
  const pick = (keys, fallback) => {
    for (const k of keys) {
      if (isValidCssColor(vars[k])) return vars[k];
    }
    return fallback;
  };
  return [
    pick(["bg", "background", "ink"], defaults[0]),
    pick(["sidebar", "titlebar", "title-bar"], defaults[1]),
    pick(["muted", "surface", "card"], defaults[2]),
    pick(["accent", "primary"], defaults[3]),
    pick(["fg", "foreground", "text"], defaults[4]),
  ];
}

async function readIndex(bucket) {
  const obj = await bucket.get(INDEX_KEY);
  if (!obj) return { version: 1, themes: [], plugins: [] };
  try {
    const parsed = await obj.json();
    return {
      version: parsed.version || 1,
      themes: Array.isArray(parsed.themes) ? parsed.themes : [],
      plugins: Array.isArray(parsed.plugins) ? parsed.plugins : [],
    };
  } catch {
    return { version: 1, themes: [], plugins: [] };
  }
}

async function writeIndex(bucket, index) {
  await bucket.put(INDEX_KEY, JSON.stringify(index, null, 2), {
    httpMetadata: { contentType: "application/json; charset=utf-8" },
  });
}

async function readBanned(bucket) {
  const obj = await bucket.get(BANNED_KEY);
  if (!obj) return [];
  try {
    const arr = await obj.json();
    return Array.isArray(arr) ? arr : [];
  } catch {
    return [];
  }
}

async function checkAndBumpRateLimit(bucket, userId) {
  const key = `ratelimit/${userId}.json`;
  const now = Math.floor(Date.now() / 1000);
  const cutoff = now - 3600;
  let stamps = [];
  const obj = await bucket.get(key);
  if (obj) {
    try {
      const parsed = await obj.json();
      if (Array.isArray(parsed)) stamps = parsed.filter((t) => typeof t === "number" && t > cutoff);
    } catch {
      stamps = [];
    }
  }
  if (stamps.length >= MAX_UPLOADS_PER_HOUR) {
    return false;
  }
  stamps.push(now);
  await bucket.put(key, JSON.stringify(stamps), {
    httpMetadata: { contentType: "application/json; charset=utf-8" },
  });
  return true;
}

async function notifyDiscord(env, title, fields) {
  if (!env.DISCORD_WEBHOOK_URL) return;
  try {
    await fetch(env.DISCORD_WEBHOOK_URL, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        embeds: [{ title, color: 0x5dde89, fields, timestamp: new Date().toISOString() }],
      }),
    });
  } catch {
    // Non-fatal
  }
}

function isAdmin(request, env) {
  if (!env.ADMIN_TOKEN) return false;
  return (request.headers.get("Authorization") || "") === `Bearer ${env.ADMIN_TOKEN}`;
}

export default {
  async fetch(request, env) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS });
    }

    const url = new URL(request.url);
    const path = url.pathname;
    const baseUrl = (env.PUBLIC_BASE_URL || url.origin).replace(/\/$/, "");
    const signingSecret = env.JWT_SECRET || env.ADMIN_TOKEN;

    // 1. Public catalog index
    if (request.method === "GET" && (path === "/index.json" || path === "/")) {
      const index = await readIndex(env.MARKETPLACE_BUCKET);
      return json(index, 200, { "Cache-Control": "public, max-age=60" });
    }

    // 2. Published theme CSS file
    const cssMatch = request.method === "GET" && path.match(/^\/themes\/([a-z0-9_-]+)\.css$/);
    if (cssMatch) {
      const obj = await env.MARKETPLACE_BUCKET.get(`themes/${cssMatch[1]}.css`);
      if (!obj) return json({ error: "Theme not found." }, 404);
      return new Response(obj.body, {
        status: 200,
        headers: {
          "Content-Type": "text/css; charset=utf-8",
          "Cache-Control": "public, max-age=300",
          ...CORS,
        },
      });
    }

    // 2b. Published community plugin bundle
    const pluginMatch = request.method === "GET" && path.match(/^\/plugins\/([a-z0-9_-]+)\/bundle\.json$/);
    if (pluginMatch) {
      const obj = await env.MARKETPLACE_BUCKET.get(`plugins/${pluginMatch[1]}/bundle.json`);
      if (!obj) return json({ error: "Plugin not found." }, 404);
      return new Response(obj.body, {
        status: 200,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "public, max-age=300",
          ...CORS,
        },
      });
    }

    // 3. Discord OAuth2 start (called from Desktop browser launch)
    if (request.method === "GET" && path === "/auth/discord/start") {
      if (!env.DISCORD_CLIENT_ID || !env.DISCORD_CLIENT_SECRET || !signingSecret) {
        return html("<h3>Discord login is not configured on the Marketplace server yet.</h3>", 503);
      }
      const port = Number(url.searchParams.get("port"));
      const nonce = String(url.searchParams.get("nonce") || "");
      if (!Number.isInteger(port) || port < 1024 || port > 65535 || nonce.length < 8 || nonce.length > 128) {
        return html("<h3>Invalid login request.</h3>", 400);
      }
      const state = await signToken(
        { port, nonce, exp: Math.floor(Date.now() / 1000) + 600 },
        signingSecret,
      );
      const authorize = new URL("https://discord.com/api/oauth2/authorize");
      authorize.searchParams.set("client_id", env.DISCORD_CLIENT_ID);
      authorize.searchParams.set("redirect_uri", `${baseUrl}/auth/discord/callback`);
      authorize.searchParams.set("response_type", "code");
      authorize.searchParams.set("scope", "identify");
      authorize.searchParams.set("state", state);
      return Response.redirect(authorize.toString(), 302);
    }

    // 4. Discord OAuth2 callback -> redirects back to Desktop's 127.0.0.1 listener
    if (request.method === "GET" && path === "/auth/discord/callback") {
      if (!env.DISCORD_CLIENT_ID || !env.DISCORD_CLIENT_SECRET || !signingSecret) {
        return html("<h3>Discord login is not configured.</h3>", 503);
      }
      const code = url.searchParams.get("code");
      const stateRaw = url.searchParams.get("state");
      const state = await verifyToken(stateRaw, signingSecret);
      if (!code || !state || !state.port || !state.nonce) {
        return html("<h3>Invalid or expired login state. Please try signing in again from OpenMouse Desktop.</h3>", 400);
      }

      const tokenRes = await fetch("https://discord.com/api/v10/oauth2/token", {
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: new URLSearchParams({
          client_id: env.DISCORD_CLIENT_ID,
          client_secret: env.DISCORD_CLIENT_SECRET,
          grant_type: "authorization_code",
          code,
          redirect_uri: `${baseUrl}/auth/discord/callback`,
        }),
      });
      if (!tokenRes.ok) {
        return html("<h3>Discord authorization failed. Please try again.</h3>", 502);
      }
      const tokenData = await tokenRes.json();
      const userRes = await fetch("https://discord.com/api/v10/users/@me", {
        headers: { Authorization: `Bearer ${tokenData.access_token}` },
      });
      if (!userRes.ok) {
        return html("<h3>Could not read your Discord profile. Please try again.</h3>", 502);
      }
      const user = await userRes.json();
      const displayName = String(user.global_name || user.username || "Discord User").slice(0, 32);
      const sessionToken = await signToken(
        {
          sub: String(user.id),
          username: displayName,
          exp: Math.floor(Date.now() / 1000) + TOKEN_TTL_SEC,
        },
        signingSecret,
      );

      const local = new URL(`http://127.0.0.1:${state.port}/callback`);
      local.searchParams.set("token", sessionToken);
      local.searchParams.set("user", displayName);
      local.searchParams.set("uid", String(user.id));
      local.searchParams.set("nonce", state.nonce);
      return Response.redirect(local.toString(), 302);
    }

    // 5. Direct in-app theme submission (requires verified Discord session)
    if (request.method === "POST" && path === "/api/themes/submit") {
      if (!signingSecret) {
        return json({ error: "Server authentication is not configured." }, 503);
      }
      const auth = request.headers.get("Authorization") || "";
      const bearer = auth.startsWith("Bearer ") ? auth.slice(7).trim() : "";
      const session = await verifyToken(bearer, signingSecret);
      if (!session || !session.sub || !session.username) {
        return json({ error: "Sign in with Discord first to publish themes." }, 401);
      }

      const banned = await readBanned(env.MARKETPLACE_BUCKET);
      if (banned.includes(session.sub)) {
        return json({ error: "Your account is not permitted to publish themes." }, 403);
      }

      const allowed = await checkAndBumpRateLimit(env.MARKETPLACE_BUCKET, session.sub);
      if (!allowed) {
        return json({ error: `Rate limit reached (max ${MAX_UPLOADS_PER_HOUR} uploads per hour).` }, 429);
      }

      let body;
      try {
        body = await request.json();
      } catch {
        return json({ error: "Invalid JSON body." }, 400);
      }

      const css = typeof body.css === "string" ? body.css : "";
      if (!css.trim()) return json({ error: "Missing CSS content." }, 400);
      if (new TextEncoder().encode(css).length > MAX_CSS_BYTES) {
        return json({ error: "Theme CSS exceeds the 64 KB limit." }, 413);
      }

      const vars = parseCssVariables(css);
      const requiredTokens = [
        ["--bg", ["bg", "background", "ink"]],
        ["--sidebar", ["sidebar", "titlebar", "title-bar"]],
        ["--muted", ["muted", "surface", "card"]],
        ["--border", ["border", "line"]],
        ["--fg", ["fg", "foreground", "text"]],
        ["--muted-fg", ["muted-fg", "muted-foreground", "faint", "subtext"]],
        ["--accent", ["accent", "primary"]],
        ["--danger", ["danger", "error", "red"]],
      ];
      const missingTokens = requiredTokens
        .filter(([, keys]) => !keys.some((k) => isValidCssColor(vars[k])))
        .map(([label]) => label);
      if (missingTokens.length > 0) {
        return json(
          { error: `Theme is incomplete - missing or invalid color tokens: ${missingTokens.join(", ")}` },
          400,
        );
      }

      const name = String(body.name || "").trim().slice(0, 48);
      if (!name) return json({ error: "Theme name is required." }, 400);
      const id = sanitizeId(body.id || name);
      if (!id) return json({ error: "Invalid theme id." }, 400);
      const author = String(session.username).trim().slice(0, 32);
      const version = String(body.version || "1.0.0").trim().slice(0, 16) || "1.0.0";
      const description = String(body.description || "").trim().slice(0, 140);
      if (!description) return json({ error: "Theme description is required." }, 400);
      const mode = String(body.mode || "dark").toLowerCase() === "light" ? "light" : "dark";

      const index = await readIndex(env.MARKETPLACE_BUCKET);
      const existing = index.themes.find((t) => t.id === id);
      if (existing && (existing.verified || (existing.author_id && existing.author_id !== session.sub))) {
        return json({ error: `A theme with id "${id}" is already owned by another author.` }, 409);
      }

      const entry = {
        id,
        name,
        author,
        author_id: session.sub,
        version,
        description,
        mode,
        verified: false,
        swatches: extractSwatches(vars, mode === "light"),
        css_url: `${baseUrl}/themes/${id}.css`,
      };

      const autoPublish = String(env.AUTO_PUBLISH || "true").toLowerCase() === "true";
      if (autoPublish) {
        await env.MARKETPLACE_BUCKET.put(`themes/${id}.css`, css, {
          httpMetadata: { contentType: "text/css; charset=utf-8" },
        });
        const idx = index.themes.findIndex((t) => t.id === id);
        if (idx >= 0) index.themes[idx] = entry;
        else index.themes.push(entry);
        await writeIndex(env.MARKETPLACE_BUCKET, index);

        await notifyDiscord(env, `New Marketplace Theme Published: ${name}`, [
          { name: "ID", value: `\`${id}\``, inline: true },
          { name: "Author", value: `${author} (\`${session.sub}\`)`, inline: true },
          { name: "Mode", value: mode, inline: true },
          { name: "Description", value: description },
        ]);

        return json({ status: "published", theme: entry }, 201);
      }

      await env.MARKETPLACE_BUCKET.put(`pending/${id}.json`, JSON.stringify({ entry, css }), {
        httpMetadata: { contentType: "application/json; charset=utf-8" },
      });
      await notifyDiscord(env, `New Theme Pending Review: ${name}`, [
        { name: "ID", value: `\`${id}\``, inline: true },
        { name: "Author", value: `${author} (\`${session.sub}\`)`, inline: true },
        { name: "Approve", value: `\`POST /api/admin/themes/${id}/approve\`` },
      ]);
      return json({ status: "pending", theme: entry }, 202);
    }

    // 5b. Direct in-app community plugin submission (requires verified Discord session)
    if (request.method === "POST" && path === "/api/plugins/submit") {
      if (!signingSecret) {
        return json({ error: "Server authentication is not configured." }, 503);
      }
      const auth = request.headers.get("Authorization") || "";
      const bearer = auth.startsWith("Bearer ") ? auth.slice(7).trim() : "";
      const session = await verifyToken(bearer, signingSecret);
      if (!session || !session.sub || !session.username) {
        return json({ error: "Sign in with Discord first to publish plugins." }, 401);
      }

      const banned = await readBanned(env.MARKETPLACE_BUCKET);
      if (banned.includes(session.sub)) {
        return json({ error: "Your account is not permitted to publish plugins." }, 403);
      }

      const allowed = await checkAndBumpRateLimit(env.MARKETPLACE_BUCKET, session.sub);
      if (!allowed) {
        return json({ error: `Rate limit reached (max ${MAX_UPLOADS_PER_HOUR} uploads per hour).` }, 429);
      }

      let body;
      try {
        body = await request.json();
      } catch {
        return json({ error: "Invalid JSON body." }, 400);
      }

      const manifest = body.manifest && typeof body.manifest === "object" ? body.manifest : null;
      const script = typeof body.script === "string" ? body.script : "";
      if (!manifest) return json({ error: "Missing plugin manifest." }, 400);
      if (!script.trim()) return json({ error: "Missing plugin script." }, 400);
      if (new TextEncoder().encode(script).length > MAX_PLUGIN_SCRIPT_BYTES) {
        return json({ error: "Plugin script exceeds the 256 KB limit." }, 413);
      }

      const name = String(manifest.name || "").trim().slice(0, 48);
      if (!name) return json({ error: "Plugin name is required." }, 400);
      const id = sanitizeId(manifest.id || name);
      if (!id) return json({ error: "Invalid plugin id." }, 400);
      if (RESERVED_PLUGIN_IDS.has(id)) {
        return json({ error: `Plugin id "${id}" is reserved for an official built-in plugin.` }, 409);
      }
      const author = String(session.username).trim().slice(0, 32);
      const version = String(manifest.version || "1.0.0").trim().slice(0, 16) || "1.0.0";
      const description = String(manifest.description || "").trim().slice(0, 160);
      if (!description) return json({ error: "Plugin description is required." }, 400);
      const icon = sanitizeId(manifest.icon || "plug") || "plug";
      const permissions = Array.isArray(manifest.permissions)
        ? manifest.permissions.filter((p) => typeof p === "string" && ALLOWED_PERMISSIONS.has(p))
        : [];
      const settings = Array.isArray(manifest.settings) ? manifest.settings.slice(0, 24) : [];
      const homepage = typeof manifest.homepage === "string" && /^https?:\/\//i.test(manifest.homepage.trim())
        ? manifest.homepage.trim().slice(0, 200)
        : null;

      const index = await readIndex(env.MARKETPLACE_BUCKET);
      const existing = index.plugins.find((p) => p.id === id);
      if (existing && (existing.verified || (existing.author_id && existing.author_id !== session.sub))) {
        return json({ error: `A plugin with id "${id}" is already owned by another author.` }, 409);
      }

      const cleanManifest = {
        id,
        name,
        author,
        version,
        description,
        verified: false,
        builtin: false,
        icon,
        permissions,
        settings,
        entry: "main.js",
        ...(homepage ? { homepage } : {}),
      };

      const entry = {
        id,
        name,
        author,
        author_id: session.sub,
        version,
        description,
        verified: false,
        builtin: false,
        icon,
        permissions,
        ...(homepage ? { homepage } : {}),
        bundle_url: `${baseUrl}/plugins/${id}/bundle.json`,
      };

      const bundle = { manifest: cleanManifest, script };
      const autoPublishPlugins = String(env.AUTO_PUBLISH_PLUGINS || "false").toLowerCase() === "true";

      if (autoPublishPlugins) {
        await env.MARKETPLACE_BUCKET.put(`plugins/${id}/bundle.json`, JSON.stringify(bundle, null, 2), {
          httpMetadata: { contentType: "application/json; charset=utf-8" },
        });
        const idx = index.plugins.findIndex((p) => p.id === id);
        if (idx >= 0) index.plugins[idx] = entry;
        else index.plugins.push(entry);
        await writeIndex(env.MARKETPLACE_BUCKET, index);

        await notifyDiscord(env, `New Marketplace Plugin Published: ${name}`, [
          { name: "ID", value: `\`${id}\``, inline: true },
          { name: "Author", value: `${author} (\`${session.sub}\`)`, inline: true },
          { name: "Permissions", value: permissions.length ? permissions.join(", ") : "none", inline: true },
          { name: "Description", value: description },
        ]);
        return json({ status: "published", plugin: entry }, 201);
      }

      await env.MARKETPLACE_BUCKET.put(`pending-plugins/${id}.json`, JSON.stringify({ entry, bundle }), {
        httpMetadata: { contentType: "application/json; charset=utf-8" },
      });
      await notifyDiscord(env, `New Plugin Pending Review: ${name}`, [
        { name: "ID", value: `\`${id}\``, inline: true },
        { name: "Author", value: `${author} (\`${session.sub}\`)`, inline: true },
        { name: "Permissions", value: permissions.length ? permissions.join(", ") : "none", inline: true },
        { name: "Approve", value: `\`POST /api/admin/plugins/${id}/approve\`` },
      ]);
      return json({ status: "pending", plugin: entry }, 202);
    }

    // 6. Admin moderation endpoints
    const banMatch = request.method === "POST" && path.match(/^\/api\/admin\/users\/([0-9]+)\/ban$/);
    if (banMatch) {
      if (!isAdmin(request, env)) return json({ error: "Unauthorized." }, 401);
      const userId = banMatch[1];
      const banned = await readBanned(env.MARKETPLACE_BUCKET);
      if (!banned.includes(userId)) {
        banned.push(userId);
        await env.MARKETPLACE_BUCKET.put(BANNED_KEY, JSON.stringify(banned), {
          httpMetadata: { contentType: "application/json; charset=utf-8" },
        });
      }
      return json({ status: "banned", user_id: userId });
    }

    const adminMatch = path.match(/^\/api\/admin\/themes\/([a-z0-9_-]+)(?:\/(approve|verify))?$/);
    if (adminMatch) {
      if (!isAdmin(request, env)) return json({ error: "Unauthorized." }, 401);
      const [, id, action] = adminMatch;
      const index = await readIndex(env.MARKETPLACE_BUCKET);

      if (request.method === "POST" && action === "approve") {
        const pending = await env.MARKETPLACE_BUCKET.get(`pending/${id}.json`);
        if (!pending) return json({ error: "No pending submission for that id." }, 404);
        const { entry, css } = await pending.json();
        await env.MARKETPLACE_BUCKET.put(`themes/${id}.css`, css, {
          httpMetadata: { contentType: "text/css; charset=utf-8" },
        });
        const idx = index.themes.findIndex((t) => t.id === id);
        if (idx >= 0) index.themes[idx] = entry;
        else index.themes.push(entry);
        await writeIndex(env.MARKETPLACE_BUCKET, index);
        await env.MARKETPLACE_BUCKET.delete(`pending/${id}.json`);
        return json({ status: "published", theme: entry });
      }

      if (request.method === "POST" && action === "verify") {
        const theme = index.themes.find((t) => t.id === id);
        if (!theme) return json({ error: "Theme not found." }, 404);
        theme.verified = !theme.verified;
        await writeIndex(env.MARKETPLACE_BUCKET, index);
        return json({ status: "updated", theme });
      }

      if (request.method === "DELETE" && !action) {
        index.themes = index.themes.filter((t) => t.id !== id);
        await writeIndex(env.MARKETPLACE_BUCKET, index);
        await env.MARKETPLACE_BUCKET.delete(`themes/${id}.css`);
        await env.MARKETPLACE_BUCKET.delete(`pending/${id}.json`);
        return json({ status: "deleted", id });
      }
    }

    const adminPluginMatch = path.match(/^\/api\/admin\/plugins\/([a-z0-9_-]+)(?:\/(approve|verify))?$/);
    if (adminPluginMatch) {
      if (!isAdmin(request, env)) return json({ error: "Unauthorized." }, 401);
      const [, id, action] = adminPluginMatch;
      const index = await readIndex(env.MARKETPLACE_BUCKET);

      if (request.method === "POST" && action === "approve") {
        const pending = await env.MARKETPLACE_BUCKET.get(`pending-plugins/${id}.json`);
        if (!pending) return json({ error: "No pending plugin submission for that id." }, 404);
        const { entry, bundle } = await pending.json();
        await env.MARKETPLACE_BUCKET.put(`plugins/${id}/bundle.json`, JSON.stringify(bundle, null, 2), {
          httpMetadata: { contentType: "application/json; charset=utf-8" },
        });
        const idx = index.plugins.findIndex((p) => p.id === id);
        if (idx >= 0) index.plugins[idx] = entry;
        else index.plugins.push(entry);
        await writeIndex(env.MARKETPLACE_BUCKET, index);
        await env.MARKETPLACE_BUCKET.delete(`pending-plugins/${id}.json`);
        return json({ status: "published", plugin: entry });
      }

      if (request.method === "POST" && action === "verify") {
        const plugin = index.plugins.find((p) => p.id === id);
        if (!plugin) return json({ error: "Plugin not found." }, 404);
        plugin.verified = !plugin.verified;
        await writeIndex(env.MARKETPLACE_BUCKET, index);
        return json({ status: "updated", plugin });
      }

      if (request.method === "DELETE" && !action) {
        index.plugins = index.plugins.filter((p) => p.id !== id);
        await writeIndex(env.MARKETPLACE_BUCKET, index);
        await env.MARKETPLACE_BUCKET.delete(`plugins/${id}/bundle.json`);
        await env.MARKETPLACE_BUCKET.delete(`pending-plugins/${id}.json`);
        return json({ status: "deleted", id });
      }
    }

    return json({ error: "Not found." }, 404);
  },
};
