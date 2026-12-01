/**
 * OpenMouse Marketplace Worker (Cloudflare Workers + R2)
 *
 * Endpoints:
 *   GET  /index.json                  — Published Marketplace catalog (themes + future plugins)
 *   GET  /themes/<id>.css             — Published CSS theme file
 *   POST /api/themes/submit           — Direct in-app theme submission
 *   POST /api/admin/themes/<id>/verify   — Toggle "Verified by OpenMouse" (Bearer ADMIN_TOKEN)
 *   POST /api/admin/themes/<id>/approve  — Publish a pending submission (Bearer ADMIN_TOKEN)
 *   DELETE /api/admin/themes/<id>        — Remove a theme from the catalog (Bearer ADMIN_TOKEN)
 */

const MAX_CSS_BYTES = 64 * 1024;
const INDEX_KEY = "index.json";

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

function sanitizeId(raw) {
  return String(raw || "")
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
}

function parseCssVariables(css) {
  const stripped = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const vars = {};
  for (const segment of stripped.split(/[;{}]/)) {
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

async function notifyDiscord(env, title, fields) {
  if (!env.DISCORD_WEBHOOK_URL) return;
  try {
    await fetch(env.DISCORD_WEBHOOK_URL, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        embeds: [
          {
            title,
            color: 0x5dde89,
            fields,
            timestamp: new Date().toISOString(),
          },
        ],
      }),
    });
  } catch {
    // Non-fatal: webhook failures never block theme publishing.
  }
}

function isAdmin(request, env) {
  if (!env.ADMIN_TOKEN) return false;
  const auth = request.headers.get("Authorization") || "";
  return auth === `Bearer ${env.ADMIN_TOKEN}`;
}

export default {
  async fetch(request, env) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS });
    }

    const url = new URL(request.url);
    const path = url.pathname;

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

    // 3. Direct in-app theme submission
    if (request.method === "POST" && path === "/api/themes/submit") {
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
          { error: `Theme is incomplete — missing or invalid color tokens: ${missingTokens.join(", ")}` },
          400,
        );
      }

      const name = String(body.name || "").trim().slice(0, 48);
      if (!name) return json({ error: "Theme name is required." }, 400);
      const id = sanitizeId(body.id || name);
      if (!id) return json({ error: "Invalid theme id." }, 400);
      const author = String(body.author || "").trim().slice(0, 32);
      if (!author) return json({ error: "Theme author is required." }, 400);
      const version = String(body.version || "1.0.0").trim().slice(0, 16) || "1.0.0";
      const description = String(body.description || "").trim().slice(0, 140);
      if (!description) return json({ error: "Theme description is required." }, 400);
      const mode = String(body.mode || "dark").toLowerCase() === "light" ? "light" : "dark";

      const index = await readIndex(env.MARKETPLACE_BUCKET);
      const existing = index.themes.find((t) => t.id === id);
      if (existing && (existing.verified || existing.author.toLowerCase() !== author.toLowerCase())) {
        return json({ error: `A theme with id "${id}" already exists. Rename your theme file and try again.` }, 409);
      }

      const baseUrl = (env.PUBLIC_BASE_URL || url.origin).replace(/\/$/, "");
      const entry = {
        id,
        name,
        author,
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
          { name: "Author", value: author, inline: true },
          { name: "Mode", value: mode, inline: true },
          { name: "Description", value: description || "(none)" },
        ]);

        return json({ status: "published", theme: entry }, 201);
      }

      await env.MARKETPLACE_BUCKET.put(`pending/${id}.json`, JSON.stringify({ entry, css }), {
        httpMetadata: { contentType: "application/json; charset=utf-8" },
      });
      await notifyDiscord(env, `New Theme Pending Review: ${name}`, [
        { name: "ID", value: `\`${id}\``, inline: true },
        { name: "Author", value: author, inline: true },
        { name: "Approve", value: `\`POST /api/admin/themes/${id}/approve\`` },
      ]);
      return json({ status: "pending", theme: entry }, 202);
    }

    // 4. Admin moderation endpoints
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

    return json({ error: "Not found." }, 404);
  },
};
