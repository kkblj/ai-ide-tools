const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");

const workflowPath = path.join(__dirname, "..", "..", ".github", "workflows", "unsigned-packages.yml");
const workflow = fs.readFileSync(workflowPath, "utf8").replace(/\r\n/g, "\n");

function jobBody(name, nextName) {
  const startMarker = `  ${name}:`;
  const start = workflow.indexOf(startMarker);
  assert.notEqual(start, -1, `missing ${name} job`);
  const end = nextName ? workflow.indexOf(`  ${nextName}:`, start + startMarker.length) : workflow.length;
  assert.notEqual(end, -1, `missing ${nextName} job`);
  return workflow.slice(start, end);
}

test("unsigned-packages workflow runs preflight tests and shares one frontend build across all platforms", () => {
  const preflight = jobBody("preflight", "windows");
  assert.match(preflight, /npm run typecheck/);
  assert.match(preflight, /npm test/);
  assert.match(preflight, /npm run test:release/);
  assert.match(preflight, /scripts\/dev-process-session\.test\.cjs/);
  assert.match(preflight, /tests\/codex_split_webview\.test\.cjs/);
  assert.match(preflight, /codex_app_enhancements\/\*\.test\.cjs/);
  assert.match(preflight, /npm run build/);
  assert.match(preflight, /name: unsigned-frontend-dist/);
});

test("unsigned-packages workflow builds Windows (MSI, NSIS, portable), Linux (x86_64, aarch64), and macOS (arm64, x64)", () => {
  const windows = jobBody("windows", "linux");
  assert.match(windows, /needs: preflight/);
  assert.match(windows, /runs-on: windows-latest/);
  assert.match(windows, /--bundles msi,nsis/);
  assert.match(windows, /scripts\/release\/build_windows_portable\.cjs/);
  assert.match(windows, /name: windows-x64/);

  const linux = jobBody("linux", "macos");
  assert.match(linux, /needs: preflight/);
  assert.match(linux, /label: x86_64/);
  assert.match(linux, /label: aarch64/);
  assert.match(linux, /LINUXDEPLOY_EXCLUDED_LIBRARIES: libwayland-\*/);

  const macos = jobBody("macos", "publish");
  assert.match(macos, /needs: preflight/);
  assert.match(macos, /label: arm64/);
  assert.match(macos, /label: x64/);
  assert.match(macos, /node scripts\/tauri\.cjs build/);
});

test("unsigned-packages publish job waits for all platforms, writes SHA256SUMS.txt, and publishes draft-safely", () => {
  const publish = jobBody("publish");
  assert.match(publish, /needs:[\s\S]*- preflight[\s\S]*- windows[\s\S]*- linux[\s\S]*- macos/);
  assert.match(publish, /sha256sum > SHA256SUMS\.txt/);
  assert.match(publish, /node scripts\/release\/upload_release_assets\.cjs/);
  assert.match(publish, /gh release create "\$\{RELEASE_TAG\}" --draft/);
});
