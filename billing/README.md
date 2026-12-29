# Founding launch

Start with node billing/test.mjs. This uses simulated Stripe and Resend requests.
The checked-in public key is for testing only. Never deploy the test key for paid sales.

1. Use a Stripe sandbox secret in STRIPE_SECRET_KEY and run node billing/setup.mjs once. Save the link ID and URL. Use one link per environment. Creating additional links would give each its own 100-payment limit. Stripe counts completed orders, not distinct email addresses.
2. Deploy from billing with npx wrangler deploy. Configure Worker secrets via npx wrangler secret put NAME. Set MODE to test, LINK_ID to the returned ID, APP_URL to the hosted HTTPS app directory, FROM to a verified sender, RESEND_KEY to the email API key and SIGNING_KEY to the base64 contents of the private test key in the operator home directory. Never commit private keys. Keep encrypted backups.
3. In Stripe register the Worker /stripe webhook for checkout.session.completed and checkout.session.async_payment_succeeded. Set WEBHOOK_SECRET to its signing secret. Complete a sandbox checkout. Confirm email delivery, offline reactivation, and retry behavior. Check failed deliveries in Stripe and replay after fixing errors.
4. Before launch verify Stripe payouts and charges, sender domain, refund terms and support contact. Generate separate production keys with node billing/keys.mjs live. Use a separate production Worker and live webhook. Run node billing/setup.mjs --live with a live secret once. Set production secrets including MODE live. Never share the link until fulfillment is ready.
5. From the repository root run node billing/enable.mjs LIVE_LINK_URL LIVE_PUBLIC_KEY once. Inspect the diff and publish docs over HTTPS. Keep the original origin for existing browser libraries or provide migration before moving domains.

Licenses are transferable bearer keys. Offline activation has no device limit or automatic refund revocation. Review schedules are local to each browser. Resend retry deduplication is time limited. Replays issue the same license. The same key unlocks Windows audio export, CUDA acceleration and web spaced repetition. Rebuild and repackage both Windows editions after enable.mjs updates the public key. Never distribute test-key binaries as production builds.
