# OpenMouse Marketplace Worker

Zero-dependency Cloudflare Worker + R2 backend powering direct in-app CSS theme uploads (and future plugin listings) at `https://marketplace.openmouse.app`.

## Deploy (3 steps)

```bash
cd marketplace-worker

# 1. Create the R2 bucket (free tier: 10 GB storage, zero egress fees)
npx wrangler r2 bucket create openmouse-marketplace

# 2. Set Discord OAuth + moderation secrets
npx wrangler secret put ADMIN_TOKEN
npx wrangler secret put DISCORD_CLIENT_ID
npx wrangler secret put DISCORD_CLIENT_SECRET
# Optional: separate JWT signing secret (falls back to ADMIN_TOKEN if unset)
npx wrangler secret put JWT_SECRET
# Optional: get a Discord embed whenever someone submits a theme
npx wrangler secret put DISCORD_WEBHOOK_URL

# In the Discord Developer Portal (OAuth2 -> Redirects), add:
#   https://marketplace.openmouse.app/auth/discord/callback

# 3. Deploy
npx wrangler deploy
```

Then uncomment the `routes` block in `wrangler.toml` (or attach `marketplace.openmouse.app` under **Workers → Settings → Domains & Routes** in Cloudflare) and redeploy.

## Moderation API

```bash
# Toggle "Verified by OpenMouse" on a theme
curl -X POST https://marketplace.openmouse.app/api/admin/themes/<id>/verify \
  -H "Authorization: Bearer $ADMIN_TOKEN"

# Approve a pending theme (when AUTO_PUBLISH = "false")
curl -X POST https://marketplace.openmouse.app/api/admin/themes/<id>/approve \
  -H "Authorization: Bearer $ADMIN_TOKEN"

# Remove a theme
curl -X DELETE https://marketplace.openmouse.app/api/admin/themes/<id> \
  -H "Authorization: Bearer $ADMIN_TOKEN"

# Publish or update a native sidecar plugin (release-free download/update)
curl -X POST https://marketplace.openmouse.app/api/admin/plugins \
  -H "Authorization: Bearer $ADMIN_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"id":"my-plugin","name":"My Plugin","author":"OpenMouse","version":"1.0.0","description":"...","verified":true,"platforms":{"windows-x86_64":{"url":"https://...","sha256":"..."}}}'

# Toggle "Verified by OpenMouse" on a plugin
curl -X POST https://marketplace.openmouse.app/api/admin/plugins/<id>/verify \
  -H "Authorization: Bearer $ADMIN_TOKEN"

# Remove a plugin from the catalog
curl -X DELETE https://marketplace.openmouse.app/api/admin/plugins/<id> \
  -H "Authorization: Bearer $ADMIN_TOKEN"
```
