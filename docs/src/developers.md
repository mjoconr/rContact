# Building from source

rContact is open source under the MIT license: [github.com/mjoconr/rContact](https://github.com/mjoconr/rContact).

Requirements:

- **Rust** stable 1.89 or newer
- **Node.js** 20 or newer and npm
- The Tauri prerequisites for your OS: <https://v2.tauri.app/start/prerequisites/>

```bash
git clone https://github.com/mjoconr/rContact.git
cd rContact
cargo test                                   # core + importer
cd apps/rcontact-app && npm ci && npm run build && cd ../..
cargo test --workspace                       # also the Tauri backend
```

Desktop builds use `npm run tauri build` in `apps/rcontact-app`. For the iPhone build see [docs/IOS_BUILD.md](https://github.com/mjoconr/rContact/blob/main/docs/IOS_BUILD.md), and for Android see [docs/ANDROID_BUILD.md](https://github.com/mjoconr/rContact/blob/main/docs/ANDROID_BUILD.md).

For a browser preview with made-up demo data, run `npm run dev` in `apps/rcontact-app`.

## Project layout

- `crates/rcontact-core`: models, crypto, vault, search, note scanner, merge, sync, generator, TOTP.
- `crates/rcontact-import`: METZ Phones Pro importer and the `rcontact-import` command line tool.
- `apps/rcontact-app`: the Tauri 2 app with the React + TypeScript interface.

## This manual

The manual is built with [mdBook](https://rust-lang.github.io/mdBook/) from the `docs/` folder and published to GitHub Pages by `.github/workflows/docs.yml` on pushes to `main` that change `docs/`. To preview it locally:

```bash
mdbook serve docs
```
