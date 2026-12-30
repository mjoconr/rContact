#!/usr/bin/env node
/**
 * Capture real rContact screens for the user manual.
 *
 * Starts nothing by itself: run the Vite preview first, then this script.
 * Demo data only. See README.md.
 */
import { chromium } from "playwright";
import QRCode from "qrcode";
import { spawn } from "node:child_process";
import { mkdir, writeFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "../..");
const APP = path.join(ROOT, "apps/rcontact-app");
const OUT = path.join(ROOT, "docs/src");
const BASE = "http://127.0.0.1:1420";
const MARK = "#E5484D";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitForServer(url, ms = 30000) {
  const start = Date.now();
  while (Date.now() - start < ms) {
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {
      /* retry */
    }
    await sleep(200);
  }
  throw new Error(`Timed out waiting for ${url}`);
}

async function ensureVite() {
  try {
    const res = await fetch(BASE);
    if (res.ok) return null;
  } catch {
    /* start */
  }
  const child = spawn("npm", ["run", "dev", "--", "--host", "127.0.0.1", "--port", "1420"], {
    cwd: APP,
    stdio: "ignore",
    detached: true,
  });
  child.unref();
  await waitForServer(BASE);
  return child;
}

function platformOpts(platform) {
  if (platform === "iphone") {
    return {
      viewport: { width: 390, height: 844 },
      deviceScaleFactor: 3,
      isMobile: true,
      hasTouch: true,
      colorScheme: "light",
    };
  }
  return {
    viewport: { width: 1400, height: 900 },
    deviceScaleFactor: 1,
    colorScheme: "light",
  };
}

async function openApp(browser, platform) {
  const context = await browser.newContext(platformOpts(platform));
  const page = await context.newPage();
  await page.goto(`${BASE}/?shot=1&platform=${platform}`, { waitUntil: "networkidle" });
  await page.waitForSelector(".lock-screen, .app");
  return { context, page };
}

async function unlock(page, vault = "Home") {
  const select = page.locator("select").first();
  if (await select.count()) {
    const labels = await select.locator("option").allTextContents();
    if (labels.includes(vault)) await select.selectOption({ label: vault });
  }
  await page.locator("#lock-master-password").fill("demo");
  await page.getByRole("button", { name: /Unlock/ }).click();
  await page.waitForSelector(".app");
  await sleep(250);
}

async function openSettings(page, tab) {
  await page.locator("button.settings-btn").click();
  await page.waitForSelector(".settings-tabs");
  if (tab) {
    await page.getByRole("tab", { name: tab, exact: true }).click();
    await sleep(200);
  }
}

async function clearMarks(page) {
  await page.evaluate(() => document.querySelectorAll("[data-shot-mark]").forEach((n) => n.remove()));
}

async function mark(page, targets) {
  await clearMarks(page);
  const boxes = [];
  let auto = 1;
  for (const t of targets) {
    const spec = typeof t === "string" ? { sel: t } : t;
    const loc = spec.locator ?? page.locator(spec.sel).first();
    if (!(await loc.count())) continue;
    await loc.scrollIntoViewIfNeeded().catch(() => {});
    const box = await loc.boundingBox();
    if (!box) continue;
    const n = spec.n ?? (targets.length > 1 ? auto : null);
    auto += 1;
    boxes.push({ ...box, n, zoom: !!spec.zoom });
  }
  await page.evaluate(
    ({ boxes, MARK }) => {
      for (const b of boxes) {
        const r = document.createElement("div");
        r.dataset.shotMark = "1";
        Object.assign(r.style, {
          position: "fixed",
          left: `${b.x - 4}px`,
          top: `${b.y - 4}px`,
          width: `${b.width + 8}px`,
          height: `${b.height + 8}px`,
          border: `3px solid ${MARK}`,
          borderRadius: "10px",
          pointerEvents: "none",
          zIndex: "2147483646",
          boxSizing: "border-box",
        });
        document.body.appendChild(r);
        if (b.n != null) {
          const c = document.createElement("div");
          c.dataset.shotMark = "1";
          Object.assign(c.style, {
            position: "fixed",
            left: `${b.x - 14}px`,
            top: `${b.y - 14}px`,
            width: "22px",
            height: "22px",
            borderRadius: "50%",
            background: MARK,
            color: "#fff",
            font: "700 13px/22px -apple-system, sans-serif",
            textAlign: "center",
            pointerEvents: "none",
            zIndex: "2147483647",
          });
          c.textContent = String(b.n);
          document.body.appendChild(c);
        }
      }
    },
    { boxes, MARK },
  );
  return boxes;
}

async function shot(page, file, opts = {}) {
  const { marks = [], clip, pad = 18, full = false, inset = false } = opts;
  const boxes = marks.length ? await mark(page, marks) : [];
  let clipBox = null;
  if (!full) {
    if (clip) {
      const loc = page.locator(clip).first();
      clipBox = await loc.boundingBox();
    } else if (boxes.length) {
      const x1 = Math.min(...boxes.map((b) => b.x));
      const y1 = Math.min(...boxes.map((b) => b.y));
      const x2 = Math.max(...boxes.map((b) => b.x + b.width));
      const y2 = Math.max(...boxes.map((b) => b.y + b.height));
      clipBox = { x: x1, y: y1, width: x2 - x1, height: y2 - y1 };
    }
  }
  const vp = page.viewportSize();
  const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
  const mac = vp.width >= 1200;
  let png;
  let usedClip = null;
  if (clipBox) {
    let x = Math.max(0, clipBox.x - pad);
    let y = Math.max(0, clipBox.y - pad);
    let width = Math.min(vp.width - x, clipBox.width + pad * 2);
    let height = Math.min(vp.height - y, clipBox.height + pad * 2);
    if (mac && width < 1200) {
      const target = Math.min(vp.width, 1400);
      x = Math.max(0, Math.min(x - (target - width) / 2, vp.width - target));
      width = Math.min(target, vp.width - x);
    }
    usedClip = { x, y, width, height };
    png = await page.screenshot({ clip: usedClip, type: "png" });
  } else {
    png = await page.screenshot({ type: "png", fullPage: false });
  }
  await clearMarks(page);

  if (inset && boxes[0] && (boxes[0].width < 220 || boxes[0].zoom)) {
    png = await addInset(page, png, boxes[0], dpr, usedClip, pad);
  }

  const dest = path.join(OUT, file);
  await writeFile(dest, png);
  console.log("wrote", file);
}

async function addInset(page, png, box, dpr, clipBox, pad) {
  // Re-screenshot a tight zoom of the marked control and composite it with Pillow via a small helper.
  const zoom = await page.screenshot({
    clip: {
      x: Math.max(0, box.x - 6),
      y: Math.max(0, box.y - 6),
      width: Math.min(page.viewportSize().width, box.width + 12),
      height: Math.min(page.viewportSize().height, box.height + 12),
    },
    type: "png",
  });
  const tmpMain = path.join("/tmp", `shot-main-${Date.now()}.png`);
  const tmpZoom = path.join("/tmp", `shot-zoom-${Date.now()}.png`);
  await writeFile(tmpMain, png);
  await writeFile(tmpZoom, zoom);
  const { spawnSync } = await import("node:child_process");
  const out = path.join("/tmp", `shot-inset-${Date.now()}.png`);
  const py = `
from PIL import Image, ImageDraw
main = Image.open(${JSON.stringify(tmpMain)}).convert("RGBA")
zoom = Image.open(${JSON.stringify(tmpZoom)}).convert("RGBA")
scale = 2
zoom = zoom.resize((zoom.width * scale, zoom.height * scale), Image.Resampling.NEAREST)
pad = 10
canvas_w = max(main.width, zoom.width + pad * 2)
canvas_h = main.height + zoom.height + pad * 3
canvas = Image.new("RGBA", (canvas_w, canvas_h), (255, 255, 255, 255))
canvas.paste(main, (0, 0))
zx = canvas_w - zoom.width - pad
zy = main.height + pad
canvas.paste(zoom, (zx, zy))
draw = ImageDraw.Draw(canvas)
draw.rounded_rectangle([zx - 3, zy - 3, zx + zoom.width + 2, zy + zoom.height + 2], radius=8, outline=(229, 72, 77, 255), width=3)
canvas.convert("RGB").save(${JSON.stringify(out)}, "PNG")
`;
  const r = spawnSync("python3", ["-c", py], { encoding: "utf8" });
  if (r.status !== 0) {
    console.error(r.stderr);
    return png;
  }
  const { readFile } = await import("node:fs/promises");
  return readFile(out);
}

async function fillPairingQr(page) {
  const img = page.locator(".qr-box img");
  if (!(await img.count())) return;
  const url =
    "rcontact://pair?url=" +
    encodeURIComponent("https://sync.example.com") +
    "&vault=11111111-2222-4333-8444-555555555555&name=Home&token=demo-not-a-real-token";
  const data = await QRCode.toDataURL(url, { margin: 1, width: 280 });
  await img.evaluate((el, src) => {
    el.src = src;
  }, data);
}

async function captureAll(browser) {
  // ----- Mac lock / unlock / create -----
  {
    const { context, page } = await openApp(browser, "mac");
    await shot(page, "unlock-a-vault-1-mac.png", {
      clip: ".lock-card",
      marks: ["select"],
    });
    await page.locator("#lock-master-password").fill("demo");
    await shot(page, "unlock-a-vault-2-mac.png", {
      clip: ".lock-card",
      marks: ["#lock-master-password"],
    });
    await shot(page, "unlock-a-vault-3-mac.png", {
      clip: ".lock-card",
      marks: ['button:has-text("Unlock")'],
    });
    await unlock(page);
    await shot(page, "unlock-a-vault-done-mac.png", { full: true });
    await shot(page, "introduction-1-mac.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await shot(page, "unlock-a-vault-1-iphone.png", { clip: ".lock-card", marks: ["select"] });
    await page.locator("#lock-master-password").fill("demo");
    await shot(page, "unlock-a-vault-2-iphone.png", {
      clip: ".lock-card",
      marks: ["#lock-master-password"],
    });
    await shot(page, "unlock-a-vault-3-iphone.png", {
      clip: ".lock-card",
      marks: ['button:has-text("Unlock")'],
    });
    await unlock(page);
    await shot(page, "unlock-a-vault-done-iphone.png", { full: true });
    await shot(page, "introduction-1-iphone.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await shot(page, "create-a-new-vault-1-mac.png", {
      clip: ".lock-card",
      marks: ['button:has-text("+ New Vault")'],
    });
    await page.getByRole("button", { name: "+ New Vault" }).click();
    await page.getByLabel("Vault name").fill("Family Phone Book");
    await shot(page, "create-a-new-vault-2-mac.png", {
      clip: ".modal",
      marks: ['input[placeholder*="Family"]'],
    });
    await shot(page, "create-a-new-vault-3-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Next")'],
    });
    await page.getByRole("button", { name: "Next" }).click();
    await page.locator(".modal").getByLabel("Master password").fill("demo-pass");
    await page.locator(".modal").getByLabel("Type it again").fill("demo-pass");
    await shot(page, "create-a-new-vault-4-mac.png", { clip: ".modal" });
    await shot(page, "create-a-new-vault-5-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Create Vault")'],
    });
    await page.getByRole("button", { name: "Create Vault" }).click();
    await page.waitForSelector(".app");
    await shot(page, "create-a-new-vault-done-mac.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await page.getByRole("button", { name: "+ New Vault" }).click();
    await page.getByLabel("Vault name").fill("Family Phone Book");
    await shot(page, "create-a-new-vault-2-iphone.png", { clip: ".modal", marks: ['input'] });
    await context.close();
  }

  // ----- lock / find / add / edit -----
  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await shot(page, "lock-a-vault-1-mac.png", {
      marks: ['button:has-text("Lock Vault")'],
      inset: true,
    });
    await page.getByRole("button", { name: /Lock Vault/ }).click();
    await page.waitForSelector(".lock-screen");
    await shot(page, "lock-a-vault-done-mac.png", { clip: ".lock-card" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await shot(page, "lock-a-vault-1-iphone.png", {
      full: true,
      marks: ["button.lock-btn"],
      inset: true,
    });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await shot(page, "find-a-contact-1-mac.png", {
      marks: ['input.search'],
      clip: ".topbar",
    });
    await page.locator("input.search").fill("Hale");
    await sleep(250);
    await shot(page, "find-a-contact-2-mac.png", { full: true });
    await page.locator("input.search").fill("");
    await sleep(200);
    await shot(page, "find-a-contact-3-mac.png", {
      full: true,
      marks: ['nav.alpha >> text=C'],
    });
    await page.locator("nav.alpha").getByText("C", { exact: true }).click();
    await sleep(200);
    await shot(page, "find-a-contact-done-mac.png", { full: true });
    await page.locator("nav.alpha").getByText("All", { exact: true }).click();
    await sleep(200);
    await page.locator('td[data-col="company"]').first().click();
    await page.locator("#contact-table").focus();
    await shot(page, "find-a-contact-4-mac.png", {
      full: true,
      marks: ["table.contacts tr.selected"],
    });
    await page.keyboard.type("ha");
    await page.locator(".jump-pill.show").waitFor();
    await shot(page, "find-a-contact-5-mac.png", {
      full: true,
      marks: [{ sel: ".jump-pill.show", zoom: true }],
      inset: true,
    });
    await page.keyboard.press("Enter");
    await sleep(200);
    await shot(page, "find-a-contact-6-mac.png", {
      full: true,
      marks: ["table.contacts tr.selected"],
    });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await shot(page, "find-a-contact-1-iphone.png", { marks: ["input.search"], clip: ".topbar" });
    await page.locator("input.search").fill("Hale");
    await sleep(250);
    await shot(page, "find-a-contact-done-iphone.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await shot(page, "add-a-contact-1-mac.png", { marks: ['button:has-text("New")'], clip: ".actionbar" });
    await page.getByRole("button", { name: "New", exact: true }).click();
    await page.getByLabel("First").fill("Alex");
    await page.getByLabel("Last").fill("Demo");
    await page.getByLabel("Company").fill("Sample Studio");
    await shot(page, "add-a-contact-3-mac.png", { clip: ".right-pane" });
    await shot(page, "add-a-contact-4-mac.png", { marks: ['button:has-text("Save")'], clip: ".actionbar" });
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await sleep(300);
    await shot(page, "add-a-contact-done-mac.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await shot(page, "add-a-contact-2-iphone.png", { marks: ["button.fab"], full: true, inset: true });
    await page.locator("button.fab").click();
    await shot(page, "add-a-contact-3-iphone.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await page.getByText("Maya", { exact: false }).first().click();
    await sleep(200);
    await shot(page, "edit-a-contact-1-mac.png", { clip: ".right-pane" });
    await page.getByRole("tab", { name: "Record" }).click();
    await shot(page, "edit-a-contact-3-mac.png", { clip: ".right-pane", marks: ['[role=tab]:has-text("Record")'] });
    await page.getByLabel("Mobile").fill("555-0199");
    await shot(page, "edit-a-contact-4-mac.png", { marks: ['button:has-text("Save")'], clip: ".actionbar" });
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await sleep(250);
    await shot(page, "edit-a-contact-done-mac.png", { clip: ".right-pane" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await page.getByText("Chen, Maya").click();
    await sleep(200);
    await shot(page, "edit-a-contact-2-iphone.png", { full: true, marks: ['button:has-text("Back")'] });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await page.getByText("Maya").first().click();
    await page.getByRole("tab", { name: "Address" }).click();
    await shot(page, "look-up-an-address-1-mac.png", {
      clip: ".right-pane",
      marks: ['button:has-text("Look up")'],
    });
    await page.getByRole("button", { name: "Look up" }).click();
    await page.getByLabel("Address to look up").fill("1 Example Street Sampleton");
    await shot(page, "look-up-an-address-2-mac.png", { clip: ".right-pane" });
    await shot(page, "look-up-an-address-3-mac.png", {
      clip: ".right-pane",
      marks: ['button:has-text("Search")'],
    });
    await page.getByRole("button", { name: "Search", exact: true }).click();
    await sleep(200);
    await shot(page, "look-up-an-address-4-mac.png", { clip: ".right-pane" });
    await page.locator(".address-lookup").getByText("Example Street").first().click();
    await sleep(150);
    await shot(page, "look-up-an-address-done-mac.png", { clip: ".right-pane" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await page.getByText("Maya").first().click();
    await page.getByRole("tab", { name: "Notes" }).click();
    await shot(page, "add-notes-1-mac.png", { clip: ".right-pane", marks: ['[role=tab]:has-text("Notes")'] });
    await page.getByLabel("Note 1").fill("Prefers a phone call after 5 pm.");
    await shot(page, "add-notes-2-mac.png", { clip: ".right-pane" });
    await page.getByRole("button", { name: "+ Custom fields" }).click().catch(() => {});
    await shot(page, "add-notes-3-mac.png", { clip: ".right-pane" });
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await sleep(200);
    await shot(page, "add-notes-done-mac.png", { clip: ".right-pane" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await page.getByText("Mailbox Demo").click();
    await page.getByRole("tab", { name: "Logins" }).click();
    await shot(page, "save-a-login-1-mac.png", { clip: ".right-pane", marks: ['[role=tab]:has-text("Logins")'] });
    await shot(page, "save-a-login-2-mac.png", {
      clip: ".login-card",
      marks: ['button:has-text("Show")'],
    });
    await shot(page, "save-a-login-3-mac.png", {
      clip: ".login-card",
      marks: ['button:has-text("Copy Password")'],
    });
    await page.getByRole("button", { name: "+ Add Login" }).click();
    await shot(page, "save-a-login-4-mac.png", { clip: ".right-pane", marks: ['button:has-text("+ Add Login")'] });
    await shot(page, "save-a-login-5-mac.png", { clip: ".actionbar", marks: ['button:has-text("Save")'] });
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await sleep(200);
    await shot(page, "save-a-login-done-mac.png", { clip: ".right-pane" });
    await shot(page, "generate-a-password-1-mac.png", {
      clip: ".right-pane",
      marks: ['[role=tab]:has-text("Logins")'],
    });
    await shot(page, "generate-a-password-2-mac.png", {
      clip: ".login-card",
      marks: ['button:has-text("Generate Password")'],
    });
    await page.getByRole("button", { name: /Generate Password/ }).first().click();
    await sleep(150);
    await shot(page, "generate-a-password-3-mac.png", {
      clip: "[role=alertdialog], .modal",
      marks: ['button:has-text("Replace")'],
    });
    await page.getByRole("button", { name: "Replace", exact: true }).click();
    await sleep(200);
    await shot(page, "generate-a-password-4-mac.png", { marks: ['button:has-text("Save")'], clip: ".actionbar" });
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await sleep(250);
    await shot(page, "generate-a-password-done-mac.png", { clip: ".login-card" });
    const secondLogin = page.locator(".login-card").nth(1);
    await secondLogin.scrollIntoViewIfNeeded();
    await shot(page, "turn-on-2fa-codes-1-mac.png", {
      clip: ".right-pane",
      marks: [{ locator: secondLogin.getByRole("button", { name: /2FA Code/ }) }],
    });
    await secondLogin.getByRole("button", { name: /2FA Code/ }).click();
    await sleep(150);
    await secondLogin.getByLabel(/2FA secret/).fill("JBSWY3DPEHPK3PXP");
    await sleep(200);
    await secondLogin.getByRole("button", { name: "Copy Code" }).scrollIntoViewIfNeeded();
    await shot(page, "turn-on-2fa-codes-2-mac.png", { clip: ".login-card >> nth=1" });
    await shot(page, "turn-on-2fa-codes-done-mac.png", { clip: ".login-card >> nth=1" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await page.getByText("Jordan").first().click();
    await shot(page, "delete-a-contact-1-mac.png", { marks: ['button:has-text("Delete")'], clip: ".actionbar" });
    await page.getByRole("button", { name: "Delete", exact: true }).click();
    await shot(page, "delete-a-contact-3-mac.png", { clip: "[role=alertdialog], .modal" });
    await page.getByRole("button", { name: "Move to Trash" }).click();
    await sleep(250);
    await shot(page, "delete-a-contact-done-mac.png", { full: true });
    await shot(page, "restore-a-deleted-contact-1-mac.png", {
      marks: ['button:has-text("Recently Deleted")'],
      inset: true,
    });
    await page.getByRole("button", { name: /Recently Deleted/ }).click();
    await shot(page, "restore-a-deleted-contact-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Restore")'],
    });
    await page.getByRole("button", { name: "Restore" }).first().click();
    await sleep(200);
    await shot(page, "restore-a-deleted-contact-done-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await page.getByText("Hale, Jordan").click();
    await page.locator("button[aria-label='More actions'], .more-btn, button:has-text('⋯')").first().click().catch(async () => {
      await page.locator(".actionbar-mobile button").last().click();
    });
    await sleep(200);
    await shot(page, "delete-a-contact-2-iphone.png", { full: true, marks: ['button:has-text("Delete contact")'] });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await page.getByText("Maya").first().click();
    await shot(page, "move-a-contact-1-mac.png", { marks: ['button:has-text("Move")'], clip: ".actionbar" });
    await page.getByRole("button", { name: /Move/ }).click();
    await shot(page, "move-a-contact-2-mac.png", { clip: ".modal", marks: ["select"] });
    await page.getByLabel("That vault's master password").fill("demo");
    await shot(page, "move-a-contact-3-mac.png", { clip: ".modal" });
    await shot(page, "move-a-contact-4-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Move Contact")'],
    });
    await page.getByRole("button", { name: "Move Contact" }).click();
    await sleep(350);
    await shot(page, "move-a-contact-done-mac.png", { full: true });
    await context.close();
  }

  // ----- sync shared pages -----
  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await openSettings(page, "Sync");
    await shot(page, "turn-on-sync-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Sync")'],
    });
    await page.getByLabel("Invite code").fill("rvault-invite:v1:demo-invite-not-real");
    await shot(page, "turn-on-sync-2-mac.png", {
      clip: ".invite-card",
      marks: [{ locator: page.getByLabel("Invite code") }],
    });
    await page.getByLabel("Master password (to connect this vault)").fill("demo");
    await shot(page, "turn-on-sync-3-mac.png", { clip: ".invite-card" });
    await shot(page, "turn-on-sync-4-mac.png", {
      clip: ".invite-card",
      marks: ['button:has-text("Connect & Sync")'],
    });
    await page.getByRole("button", { name: "Connect & Sync" }).click();
    await sleep(400);
    await shot(page, "turn-on-sync-done-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await openSettings(page, "Sync");
    await shot(page, "turn-on-sync-2-iphone.png", {
      clip: ".invite-card",
      marks: ['button:has-text("Scan QR")'],
    });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page, "Company Vault");
    await openSettings(page, "Sync");
    await shot(page, "add-this-vault-to-another-device-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Sync")'],
    });
    await shot(page, "add-this-vault-to-another-device-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Pair iPhone")'],
    });
    await page.getByRole("button", { name: /Pair iPhone/ }).click();
    await sleep(250);
    await fillPairingQr(page);
    await shot(page, "add-this-vault-to-another-device-3-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await shot(page, "add-this-vault-to-another-device-4-iphone.png", {
      clip: ".lock-card",
      marks: ['button:has-text("Connect to Existing Vault")'],
    });
    await page.getByRole("button", { name: /Connect to Existing Vault/ }).click();
    await shot(page, "add-this-vault-to-another-device-5-iphone.png", {
      clip: ".modal",
      marks: ['button:has-text("Scan Setup QR")'],
    });
    await page.getByRole("button", { name: /Scan Setup QR/ }).click();
    await sleep(400);
    await shot(page, "add-this-vault-to-another-device-6-iphone.png", { clip: ".modal" });
    await page.getByRole("dialog").getByLabel("Master password").fill("demo");
    await shot(page, "add-this-vault-to-another-device-7-iphone.png", {
      clip: ".modal",
      marks: ['button:has-text("Connect & Unlock")'],
    });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page, "Company Vault");
    await openSettings(page, "Shared");
    await shot(page, "share-a-vault-with-someone-1-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Invite")'],
    });
    await page.getByRole("button", { name: "Invite", exact: true }).click();
    await sleep(200);
    await page.getByLabel("Invite label (optional)").fill("Alex Demo");
    await shot(page, "share-a-vault-with-someone-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Mint member invite")'],
    });
    await page.getByRole("button", { name: "Mint member invite" }).click();
    await sleep(200);
    await shot(page, "share-a-vault-with-someone-3-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Copy invite code")'],
    });
    await shot(page, "share-a-vault-with-someone-done-mac.png", { clip: ".modal" });
    await shot(page, "stop-sharing-remove-a-member-1-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Members")'],
    });
    await page.getByRole("button", { name: "Members", exact: true }).click();
    await sleep(200);
    await shot(page, "stop-sharing-remove-a-member-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Revoke")'],
    });
    page.once("dialog", (d) => d.accept());
    await page.getByRole("button", { name: "Revoke", exact: true }).click();
    await sleep(250);
    await page.getByRole("heading", { name: "Member tokens" }).evaluate((el) => {
      el.scrollIntoView({ block: "start" });
    });
    await shot(page, "stop-sharing-remove-a-member-3-mac.png", { clip: ".modal" });
    await shot(page, "stop-sharing-remove-a-member-done-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await openSettings(page, "Shared");
    await shot(page, "link-a-shared-vault-1-mac.png", { clip: ".modal" });
    const linkSelect = page.locator(".modal select").first();
    if (await linkSelect.count()) {
      const labels = await linkSelect.locator("option").allTextContents();
      if (labels.includes("Company Vault")) await linkSelect.selectOption({ label: "Company Vault" });
    }
    await shot(page, "link-a-shared-vault-2-mac.png", { clip: ".modal", marks: [".modal select"] });
    await page.getByLabel("That vault's master password").fill("demo").catch(() => {});
    await shot(page, "link-a-shared-vault-3-mac.png", { clip: ".modal" });
    await shot(page, "link-a-shared-vault-4-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Link vault")'],
    });
    await page.getByRole("button", { name: "Link vault" }).click();
    await sleep(300);
    await page.getByRole("button", { name: "Close" }).click();
    await sleep(250);
    await shot(page, "link-a-shared-vault-done-mac.png", { full: true });
    await context.close();
  }

  // ----- import / backup / security -----
  {
    const { context, page } = await openApp(browser, "mac");
    await shot(page, "import-a-metz-database-1-mac.png", {
      clip: ".lock-card",
      marks: ['button:has-text("Import a .MDB")'],
    });
    await page.getByRole("button", { name: /Import a .MDB/ }).click();
    await shot(page, "import-a-metz-database-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Browse")'],
    });
    await page.getByRole("button", { name: "Browse…" }).click();
    await sleep(150);
    await page.getByLabel("Vault name").fill("Imported Demo");
    await shot(page, "import-a-metz-database-3-mac.png", { clip: ".modal" });
    await page.locator(".modal").getByLabel("Master password").fill("demo-pass");
    await page.locator(".modal").getByLabel("Type it again").fill("demo-pass");
    await shot(page, "import-a-metz-database-4-mac.png", { clip: ".modal" });
    await shot(page, "import-a-metz-database-5-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Import")'],
    });
    await page.locator(".modal").getByRole("button", { name: "Import", exact: true }).click();
    await sleep(400);
    await shot(page, "import-a-metz-database-done-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await openSettings(page, "Backup & Import");
    await shot(page, "save-a-backup-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Backup & Import")'],
    });
    await shot(page, "save-a-backup-3-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Export Encrypted Backup")'],
    });
    await page.getByRole("button", { name: /Export Encrypted Backup/ }).click();
    await page.locator(".toast").waitFor();
    await shot(page, "save-a-backup-done-mac.png", { full: true });
    await shot(page, "export-contacts-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Backup & Import")'],
    });
    await shot(page, "export-contacts-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Export JSON")', 'button:has-text("Export CSV")', 'button:has-text("Export vCard")'],
    });
    await page.getByRole("button", { name: "Export JSON" }).click();
    await page.locator(".toast", { hasText: "Contacts exported" }).waitFor();
    await shot(page, "export-contacts-done-mac.png", { full: true });
    await shot(page, "print-a-recovery-sheet-1-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Print Emergency Sheet")'],
    });
    await page.getByRole("button", { name: /Print Emergency Sheet/ }).click();
    await sleep(200);
    await shot(page, "print-a-recovery-sheet-2-mac.png", { full: true });
    await shot(page, "print-a-recovery-sheet-3-mac.png", {
      marks: ['button:has-text("Print")'],
      inset: true,
    });
    await shot(page, "print-a-recovery-sheet-4-mac.png", { clip: ".emergency-sheet" });
    await shot(page, "print-a-recovery-sheet-done-mac.png", { clip: ".emergency-sheet" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await openSettings(page, "Backup & Import");
    await shot(page, "save-a-backup-2-iphone.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Backup & Import")'],
    });
    await shot(page, "save-a-backup-3-iphone.png", {
      clip: ".modal",
      marks: ['button:has-text("Export Encrypted Backup")'],
    });
    await shot(page, "save-a-backup-more-iphone.png", { clip: ".modal" });
    await page.getByRole("button", { name: /Export Encrypted Backup/ }).click();
    await page.locator(".toast").waitFor();
    await shot(page, "save-a-backup-done-iphone.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await openSettings(page, "Backup & Import");
    await shot(page, "export-contacts-1-iphone.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Backup & Import")'],
    });
    await shot(page, "export-contacts-2-iphone.png", {
      clip: ".modal",
      marks: ['button:has-text("Export JSON")', 'button:has-text("Export CSV")', 'button:has-text("Export vCard")'],
    });
    await page.getByRole("button", { name: "Export JSON" }).click();
    await page.locator(".toast", { hasText: "Contacts exported" }).waitFor();
    await shot(page, "export-contacts-done-iphone.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await openSettings(page, "Security");
    await shot(page, "turn-on-quick-unlock-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Security")'],
    });
    await page.locator("#quick-unlock-master-pw").fill("demo");
    await shot(page, "turn-on-quick-unlock-2-mac.png", { clip: ".modal" });
    await shot(page, "turn-on-quick-unlock-3-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Turn")'],
    });
    await page.getByRole("button", { name: /Turn .* On/ }).click();
    await sleep(200);
    await shot(page, "turn-on-quick-unlock-done-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await openSettings(page, "Security");
    await shot(page, "change-the-master-password-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Security")'],
    });
    await page.getByLabel("Current password").fill("demo");
    await shot(page, "change-the-master-password-2-mac.png", { clip: ".modal" });
    await page.locator(".modal").getByLabel("Master password", { exact: true }).fill("demo-new");
    await page.getByLabel("Type it again").fill("demo-new");
    await shot(page, "change-the-master-password-3-mac.png", { clip: ".modal" });
    await shot(page, "change-the-master-password-4-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Change Password")'],
    });
    await page.getByRole("button", { name: "Change Password" }).click();
    await sleep(300);
    await shot(page, "change-the-master-password-done-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await unlock(page);
    await openSettings(page, "Security");
    await shot(page, "turn-on-quick-unlock-1-iphone.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await openSettings(page, "Vaults");
    await shot(page, "manage-vaults-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Vaults")'],
    });
    await shot(page, "manage-vaults-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Switch")', 'button:has-text("Rename")', 'button:has-text("Remove")'],
    });
    await shot(page, "delete-a-vault-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("Vaults")'],
    });
    await shot(page, "delete-a-vault-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Delete Vault from This Device")'],
    });
    await page.getByRole("button", { name: /Delete Vault from This Device/ }).click();
    await sleep(200);
    await shot(page, "delete-a-vault-3-mac.png", {
      clip: ".modal",
      marks: ['input[type=checkbox]'],
    });
    await page.locator(".delete-vault input[type=checkbox]").check();
    await shot(page, "delete-a-vault-4-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Continue")'],
    });
    await page.getByRole("button", { name: "Continue", exact: true }).click();
    await sleep(150);
    await page.locator(".delete-vault input[type=password]").fill("demo");
    await shot(page, "delete-a-vault-5-mac.png", { clip: ".modal" });
    await shot(page, "delete-a-vault-6-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Verify & Continue")'],
    });
    await page.getByRole("button", { name: "Verify & Continue" }).click();
    await sleep(250);
    await shot(page, "delete-a-vault-7-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Yes, Permanently Delete Vault")'],
    });
    await page.getByRole("button", { name: "Yes, Permanently Delete Vault" }).click();
    await sleep(400);
    await shot(page, "delete-a-vault-done-mac.png", { full: true });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await unlock(page);
    await openSettings(page, "About");
    await shot(page, "update-rcontact-1-mac.png", {
      clip: ".modal",
      marks: ['[role=tab]:has-text("About")'],
    });
    await shot(page, "update-rcontact-2-mac.png", {
      clip: ".modal",
      marks: ['button:has-text("Check for Updates")'],
    });
    await page.getByRole("button", { name: "Check for Updates" }).click();
    await sleep(300);
    await shot(page, "update-rcontact-done-mac.png", { clip: ".modal" });
    await shot(page, "install-rcontact-1-mac.png", { clip: ".modal" });
    await page.getByRole("tab", { name: "General", exact: true }).click();
    await sleep(200);
    await shot(page, "privacy-1-mac.png", { clip: ".modal" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "mac");
    await shot(page, "install-rcontact-done-mac.png", { clip: ".lock-card" });
    await context.close();
  }

  {
    const { context, page } = await openApp(browser, "iphone");
    await shot(page, "install-rcontact-1-iphone.png", { clip: ".lock-card" });
    await context.close();
  }
}

const vite = await ensureVite();
await mkdir(OUT, { recursive: true });
const browser = await chromium.launch();
try {
  await captureAll(browser);
} finally {
  await browser.close();
}
console.log("done");
