# Manual screenshots

These shots come from the real rContact UI (v1.0.11) in a headless browser.

The Vite preview uses the mock backend. `?shot=1&platform=mac` or `platform=iphone` hides the browser-preview banner and uses demo data only: invented names, `example.com` mail, 555 phones, vaults **Home** / **Office** / **Company Vault**, and sync server `https://sync.example.com`.

## Run

```bash
cd apps/rcontact-app && npm ci
cd ../../docs/screenshots && npm ci
npx playwright install chromium
# from the repo root, with Python Pillow installed:
python3 -m pip install pillow
node docs/screenshots/capture.mjs
```

The script starts Vite if needed, drives the UI, draws the red marks, and writes PNGs next to the manual pages in `docs/src/`.

Mac shots use a 1400×900 light window and stay 1200–1600 px wide. iPhone shots use a 390×844 viewport at 3×, then crop. No fake Mac or iPhone window chrome is added.
