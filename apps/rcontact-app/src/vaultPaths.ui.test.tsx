// Run with: npm test (bundled by test-tsx.mjs)
/// <reference types="node" />
import assert from "node:assert/strict";
import { test } from "node:test";
import { renderToStaticMarkup } from "react-dom/server";
import { MOBILE_NEW_VAULTS_HINT, VaultManager } from "./components/Vaults.tsx";
import type { KnownVaults, VaultFile } from "./types.ts";

const SANDBOX_FOLDER =
  "/private/var/mobile/Containers/Data/Application/00000000-0000-0000-0000-000000000001/Library/Application Support/example.app/vaults";
const SANDBOX_VAULT = `${SANDBOX_FOLDER}/Personal.vault`;
const HIDDEN_VAULT = `${SANDBOX_FOLDER}/Old.vault`;
const DESKTOP_FOLDER = "/home/user/.local/share/example.app/vaults";
const DESKTOP_VAULT = `${DESKTOP_FOLDER}/Personal.vault`;
const DESKTOP_HIDDEN = `${DESKTOP_FOLDER}/Old.vault`;

function vault(path: string, label: string, hidden = false): VaultFile {
  return {
    path,
    file_name: path.split("/").pop() ?? path,
    label,
    vault_id: label.toLowerCase(),
    last_opened: null,
    hidden,
  };
}

function known(folder: string, files: VaultFile[]): KnownVaults {
  return { vaults: files, last_path: files[0]?.path ?? null, open_path: files[0]?.path ?? null, folder };
}

function renderManager(opts: { mobileApp: boolean; folder: string; files: VaultFile[] }) {
  return renderToStaticMarkup(
    <VaultManager
      known={known(opts.folder, opts.files)}
      reload={async () => null}
      openPath={opts.files[0]?.path ?? null}
      onSwitch={() => {}}
      onNew={() => {}}
      mobileApp={opts.mobileApp}
    />,
  );
}

test("mobile Manage Vaults hides sandbox paths and uses private-storage wording", () => {
  const html = renderManager({
    mobileApp: true,
    folder: SANDBOX_FOLDER,
    files: [vault(SANDBOX_VAULT, "Personal"), vault(HIDDEN_VAULT, "Old", true)],
  });
  assert.match(html, /Personal/);
  assert.match(html, /Old/);
  assert.match(html, new RegExp(MOBILE_NEW_VAULTS_HINT.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  assert.doesNotMatch(html, /New vaults are created in/);
  assert.doesNotMatch(html, /vault-path/);
  assert.doesNotMatch(html, /\/private\/var\/mobile/);
  assert.doesNotMatch(html, /Application Support/);
  assert.doesNotMatch(html, /Personal\.vault/);
  assert.doesNotMatch(html, /Old\.vault/);
});

test("desktop Manage Vaults keeps the vault folder and per-vault file paths", () => {
  const html = renderManager({
    mobileApp: false,
    folder: DESKTOP_FOLDER,
    files: [vault(DESKTOP_VAULT, "Personal"), vault(DESKTOP_HIDDEN, "Old", true)],
  });
  assert.match(html, /New vaults are created in/);
  assert.match(html, new RegExp(DESKTOP_FOLDER.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  assert.match(html, /vault-path/);
  assert.match(html, new RegExp(DESKTOP_VAULT.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  assert.match(html, new RegExp(DESKTOP_HIDDEN.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  assert.doesNotMatch(html, /stored privately on this device/);
});
