# KotoBar founding setup

Keep the free project and reader at https://zaidansr.github.io/kiku/ and distribute Windows builds via GitHub Releases. Keep checkout separate. No custom domain or outbound email service is required.

The live USD 1 lifetime price and one capped link already exist. Leave the link inactive until verification, sandbox fulfillment and production configuration are complete. The cap counts completed orders, not unique buyers. Never create another production link.

1. Run node billing/test.mjs. From billing deploy separate Workers with npx wrangler deploy --name kotobar-sandbox and npx wrangler deploy --name kotobar-licenses. Use the free workers.dev origins. Disable request logging for sensitive data.
2. In a sandbox set STRIPE_SECRET_KEY and CLAIM_ORIGIN in the operator environment and run node billing/setup.mjs once. The origin must be the sandbox Worker HTTPS URL without a trailing slash.
3. Configure each Worker separately via npx wrangler secret put NAME --name WORKER. Set MODE (test or live), LINK_ID (matching payment link), STRIPE_READ_KEY (restricted to reading Checkout Sessions), and SIGNING_KEY (matching private base64 key from the operator home folder). Keep encrypted backups outside Git. Never put secrets in Pages or release assets.
4. Test a sandbox purchase with the test-key builds. Confirm Stripe redirects to /claim#{CHECKOUT_SESSION_ID} with the placeholder replaced. Confirm the key activates offline, refresh returns the same key and unpaid sessions fail. Keep the claim URL and key private. The checkout completion page is the delivery mechanism. The email webhook is optional and should stay unregistered without a verified sender.
5. Update the existing inactive live link with the production redirect and verify the URL, price, cap, payout status, support contact and refund terms before enabling it. Use the Stripe-hosted link separately from GitHub Pages. Run node billing/enable.mjs LIVE_LINK_URL LIVE_PUBLIC_KEY to check the local key only.

The Windows and web production builds share a verifier. Offline bearer licenses can be copied and cannot be automatically revoked on refund. Reissue only after verifying the purchase. Never ask a buyer to post a checkout ID or key in a public issue.
