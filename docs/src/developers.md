# Building from source

rContact is MIT licensed: [github.com/mjoconr/rContact](https://github.com/mjoconr/rContact).

You need Rust, Node.js, and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/mjoconr/rContact.git
cd rContact
cargo test
cd apps/rcontact-app && npm ci && npm run build
```

Browser preview with demo data: `npm run dev` in `apps/rcontact-app`.

## This manual

```bash
mdbook serve docs
```

To remake the screenshots, see [docs/screenshots/README.md](https://github.com/mjoconr/rContact/blob/main/docs/screenshots/README.md).

<details>
<summary>More detail</summary>

- `crates/rcontact-core`: vault, search, sync.
- `crates/rcontact-import`: METZ importer.
- `apps/rcontact-app`: the Tauri app.

iPhone build notes: [docs/IOS_BUILD.md](https://github.com/mjoconr/rContact/blob/main/docs/IOS_BUILD.md). Do not run `tauri ios init` unless you are setting up a new machine from those notes.

</details>
