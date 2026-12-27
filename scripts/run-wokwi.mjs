#!/usr/bin/env node
/* Run a firmware image for the ESP32-C6 on wokwi.com, an online simulator: open its web
 * page in a headless browser without an account, upload the image, copy the serial output
 * to stdout, and exit with the status that the last line reports.
 *
 * usage: run-wokwi.mjs <elf>
 *        run-wokwi.mjs --check     run the program of the page instead, to test this script
 *
 * It needs the npm package playwright and its Chromium, and a Python that has esptool. If
 * they are not found from here, set PLAYWRIGHT to the directory of the package, and PYTHON.
 * The ELF file becomes an image that the ROM starts from flash, as on the chip. Given the
 * ELF file, Wokwi would add a boot loader, which rejects it.
 *
 * The image goes into a web page of others, so one that contains the path of your home
 * directory is refused. Build it with RUSTFLAGS="--remap-path-prefix=$HOME=/home".
 * Nothing is saved on the site. Its terms allow free use only for personal, non-commercial
 * purposes. They also forbid automated systems that collect content from the service or may
 * disrupt it. Read them before you use this, and keep the runs few and one at a time.
 *
 * QEMU_TIMEOUT (seconds) and QEMU_STDIN (forward stdin) are as for run-qemu.sh, so that this
 * can be the runner of qemu-test.py, with --jobs 1 and --timeout 60. The time includes
 * loading, which takes several seconds. The page sends only whole lines and ends each with a
 * line feed, also where stdin has a carriage return.
 *
 * A task can print the last line too, so this trusts the image. Exit status 124 means
 * timeout, 125 that loading or the page failed, and 3 that the chip has reset.
 * WOKWI_SCREENSHOT names a file for a picture of the page at the end. If this script is
 * killed, as qemu-test.py does with blinky, playwright's directories stay in TMPDIR.
 */
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

const PAGE = "https://wokwi.com/projects/new/esp32-c6";
const DIAGRAM = new URL("wokwi-diagram.json", import.meta.url);
const TIMEOUT_MS = Number(process.env.QEMU_TIMEOUT ?? 30) * 1000;
const LAST_LINE = /^verus-kernel: exit (\d+)\r?\n/m;
const CHECK_LINE = /^Hello, ESP32-C6!\r?\n/m;
// The ROM says this at each start, and an image from flash starts through the ROM.
const RESET = /ESP-ROM:/g;

const require = createRequire(import.meta.url);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const log = (text) => console.error(`run-wokwi: ${text}`);

function flashImage(elf) {
  const dir = mkdtempSync(join(tmpdir(), "run-wokwi-"));
  try {
    const bin = join(dir, "firmware.bin");
    const options = ["--flash-mode", "dio", "--flash-freq", "40m", "--flash-size", "8MB", "-o", bin, elf];
    const command = ["-m", "esptool", "--chip", "esp32c6", "elf2image", ...options];
    execFileSync(process.env.PYTHON ?? "python3", command, { stdio: ["ignore", "ignore", "inherit"] });
    return readFileSync(bin);
  } finally {
    rmSync(dir, { recursive: true });
  }
}

/** Replace the diagram, then give the image to the command of the editor. */
async function load(page, image) {
  await page.goto(PAGE, { waitUntil: "domcontentloaded" });
  const editor = page.locator(".monaco-editor .view-lines").first();
  if (!image) {
    await editor.waitFor();
    await page.getByRole("button", { name: "Start the simulation" }).click();
    return;
  }
  await page.getByText("diagram.json", { exact: true }).first().click();
  await editor.filter({ hasText: "connections" }).click();
  await page.keyboard.press("Control+A");
  // Paste, as the editor would add brackets to typed text.
  await page.evaluate((text) => navigator.clipboard.writeText(text), readFileSync(DIAGRAM, "utf8"));
  await page.keyboard.press("Control+V");
  await sleep(1000); // the page takes over the text after a pause
  await page.keyboard.press("F1");
  await page.keyboard.insertText("Upload Firmware and Start");
  const chooser = page.waitForEvent("filechooser");
  await page.locator(".quick-input-list .monaco-list-row", { hasText: "Upload Firmware" }).first().click();
  await (await chooser).setFiles({
    name: "firmware.bin",
    mimeType: "application/octet-stream",
    buffer: image,
  });
}

/** Copy the output until the last line, and the input. Returns the exit status. */
async function run(page, last) {
  const serial = page.locator('[class*="serial-monitor_monitorContainer"]');
  const stop = page.getByRole("button", { name: "Stop the simulation" });
  await serial.or(stop).first().waitFor();
  let seen = "";
  let input = "";
  if (process.env.QEMU_STDIN) process.stdin.on("data", (data) => (input += data));
  while (performance.now() < TIMEOUT_MS) { // since the start of this process
    const text = (await serial.count()) ? await serial.first().evaluate((e) => e.textContent) : "";
    if (!text.startsWith(seen)) {
      throw new Error("the page has dropped some of the output");
    }
    process.stdout.write(text.slice(seen.length));
    seen = text;
    const found = last.exec(seen);
    if (found) return Math.min(Number(found[1] ?? 0), 255); // more would wrap around
    if ((seen.match(RESET) ?? []).length > 1) {
      log("the chip has reset");
      return 3;
    }
    for (let line; (line = /^(.*?)(?:\r\n|\r|\n)/.exec(input)); input = input.slice(line[0].length)) {
      const box = page.locator('[class*="serial-monitor_serialControls"] input');
      await box.fill(line[1]);
      await box.press("Enter");
    }
    await sleep(50);
  }
  return 124;
}

async function main() {
  const [file] = process.argv.slice(2);
  if (process.argv.length !== 3 || (file !== "--check" && !existsSync(file))) {
    log("usage: run-wokwi.mjs <elf> | --check");
    return 2;
  }
  let browser, page;
  try {
    const image = file === "--check" ? null : flashImage(file);
    if (image?.includes(homedir())) {
      throw new Error("the image contains the path of your home directory, see the top of this script");
    }
    const { chromium } = require(process.env.PLAYWRIGHT ?? "playwright");
    browser = await chromium.launch();
    page = await browser.newPage({
      viewport: { width: 1500, height: 900 },
      permissions: ["clipboard-read", "clipboard-write"], // of this browser, not of the desktop
    });
    page.setDefaultTimeout(TIMEOUT_MS);
    await load(page, image);
    return await run(page, image ? LAST_LINE : CHECK_LINE);
  } catch (error) {
    log(`failed: ${error.message}`);
    return 125;
  } finally {
    process.stdin.destroy();
    if (page && process.env.WOKWI_SCREENSHOT) {
      await page.screenshot({ path: process.env.WOKWI_SCREENSHOT }).catch(() => {});
    }
    await browser?.close();
  }
}

process.exitCode = await main();
