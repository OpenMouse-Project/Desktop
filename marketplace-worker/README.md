# OpenMouse Marketplace Worker

Zero-dependency Cloudflare Worker + R2 backend powering direct in-app CSS theme uploads (and future plugin listings) at `https://marketplace.openmouse.app`.

## Deploy (3 steps)

```bash
cd marketplace-worker

# 1. Create the R2 bucket (free tier: 10 GB storage, zero egress fees)
npx wrangler r2 bucket create openmouse-marketplace

# 2. Set moderation secrets
npx wrangler secret put ADMIN_TOKEN
# Optional: get a Discord embed whenever someone submits a theme
npx wrangler secret put DISCORD_WEBHOOK_URL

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
```
