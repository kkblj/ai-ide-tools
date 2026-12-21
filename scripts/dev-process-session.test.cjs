const assert = require('node:assert/strict');
const { spawn, execFileSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');
const { once } = require('node:events');
const { createDevProcessSession, parseUnixProcesses, parseLinuxStat } = require('./dev-process-session.cjs');

test('Linux process identity survives thread renames but distinguishes PID reuse within a second', () => {
  const sample = (name, ticks, state = 'S') => parseLinuxStat(
    `101 (${name}) ${state} 100 ${Array(17).fill('0').join(' ')} ${ticks} 42`, '/bin/node');
  const original = sample('node', 12345);
  assert.deepEqual(original, { pid: 101, parent: 100, started: '12345', executable: '/bin/node' });
  assert.deepEqual(sample('Main) Thread', 12345), original);
  assert.notDeepEqual(sample('node', 12346), original);
  assert.equal(sample('node', 12345, 'Z'), null);
});

const entry = (pid, parent, executable = '/bin/node', started = 'Mon Oct 26 12:00:00 2026') => ({ pid, parent, executable, started });

test('process parsing preserves paths with spaces and excludes zombies', () => {
  assert.deepEqual(parseUnixProcesses(' 101 1 S Mon Oct 26 12:00:00 2026 /Applications/AI IDE Tools.app/Contents/MacOS/ai-ide-tools\n 102 1 Z Mon Oct 26 12:00:01 2026 /bin/node'), [
    entry(101, 1, '/Applications/AI IDE Tools.app/Contents/MacOS/ai-ide-tools'),
  ]);
});

test('cleanup owns only its tree and tagged orphan; user clients and another installed app survive', async () => {
  let entries = [entry(100, 1), entry(101, 100), entry(102, 101, '/repo/target/debug/ai-ide-tools'),
    entry(103, 102, '/Applications/ChatGPT.app/Contents/MacOS/Codex'),
    entry(104, 1, '/repo/target/debug/ai-ide-tools'), entry(105, 1, '/Applications/AI IDE Tools.app/Contents/MacOS/ai-ide-tools'),
    entry(106, 102, '/repo/sidecars/cockpit-cliproxy/bin/cockpit-cliproxy')];
  const signals = [];
  const session = createDevProcessSession({ rootPid: 100, token: 'mine', platform: 'darwin',
    snapshot: async () => entries,
    matchesSession: async value => value.pid === 104,
    signal: (pid, name) => { signals.push([pid, name]); entries = entries.filter(value => value.pid !== pid); },
    pause: async () => {},
  });
  await session.capture();
  // Parent gone and app moved into another process group: remembered ownership remains valid.
  entries = entries.filter(value => value.pid !== 101).map(value => value.pid === 102 ? { ...value, parent: 1 } : value);
  const first = session.stop();
  assert.equal(session.stop(), first);
  await first;
  assert.deepEqual(signals.map(value => value[0]).sort((a, b) => a - b), [100, 102, 104, 106]);
  assert.deepEqual(entries.map(value => value.pid), [103, 105]);
});

test('reused process IDs are never signalled or used to adopt another process tree', async () => {
  let entries = [entry(100, 1), entry(101, 100)];
  const session = createDevProcessSession({ rootPid: 100, token: 'mine', snapshot: async () => entries,
    matchesSession: async () => false, signal: () => assert.fail('PID was reused'), pause: async () => {} });
  await session.capture();
  entries = [entry(100, 1, '/bin/node', 'Tue Oct 27 12:00:00 2026'), entry(101, 100, '/bin/node', 'Tue Oct 27 12:00:00 2026'), entry(102, 101)];
  await session.stop();
});

test('unresponsive descendants receive a bounded force-stop', async () => {
  let entries = [entry(100, 1), entry(101, 100)];
  const signals = [];
  const session = createDevProcessSession({ rootPid: 100, token: 'mine', snapshot: async () => entries,
    matchesSession: async () => false, graceMs: 0, pause: async () => {},
    signal: (pid, name) => { signals.push(name); if (name === 'SIGKILL') entries = entries.filter(value => value.pid !== pid); } });
  await session.stop();
  assert.ok(signals.includes('SIGTERM'));
  assert.ok(signals.includes('SIGKILL'));
});

test('Windows tree ownership does not need environment inspection and stops at application boundaries', async () => {
  let entries = [entry(100, 1), entry(101, 100, 'C:\\repo\\target\\debug\\ai-ide-tools.exe'),
    entry(102, 101, 'C:\\Apps\\Codex.exe'), entry(103, 101, 'C:\\repo\\cockpit-cliproxy.exe')];
  const session = createDevProcessSession({ rootPid: 100, token: 'mine', platform: 'win32', snapshot: async () => entries,
    matchesSession: async () => assert.fail('Windows must not call ps'), pause: async () => {},
    signal: pid => { entries = entries.filter(value => value.pid !== pid); } });
  await session.stop();
  assert.deepEqual(entries.map(value => value.pid), [102]);
});

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
function running(pid) {
  try { process.kill(pid, 0); return true; } catch (error) { if (error.code === 'ESRCH') return false; throw error; }
}

async function assertReaped(pid) {
  // kill(pid, 0) still succeeds until init (or the CI subreaper) collects a zombie.
  const deadline = Date.now() + 750;
  while (running(pid) && Date.now() < deadline) await sleep(20);
  assert.equal(running(pid), false, `process ${pid} was not reaped`);
}

for (const mode of ['interrupt', 'natural-exit']) {
  test(`real headless processes: ${mode} reaps a detached, SIGTERM-resistant descendant`, { skip: process.platform === 'win32', timeout: 12000 }, async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'cockpit-dev-process-test-'));
    const pidFile = path.join(dir, 'pids.json');
    const cliFile = path.join(dir, 'cli.cjs');
    const supervisorFile = path.join(dir, 'supervisor.cjs');
    fs.writeFileSync(cliFile, `
      const { spawn } = require('node:child_process');
      // Rename the Linux thread after an ownership sample, before creating
      // the worker. A changed comm must not be mistaken for PID reuse.
      if (process.platform === 'linux') {
        Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 650);
        require('node:fs').writeFileSync('/proc/self/comm', 'renamed-cli');
      }
      const worker = spawn(process.execPath, ['-e', "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000)"], { detached: true, stdio: 'ignore' });
      worker.unref();
      require('node:fs').writeFileSync(${JSON.stringify(pidFile)}, JSON.stringify([process.pid, worker.pid]));
      ${mode === 'natural-exit' ? 'setTimeout(() => process.exit(7), 1400);' : "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000);"}
    `);
    fs.writeFileSync(supervisorFile, `
      const { runDevCommand } = require(${JSON.stringify(require.resolve('./dev-process-session.cjs'))});
      runDevCommand(process.execPath, [${JSON.stringify(cliFile)}]).then(code => { process.exitCode = code; });
    `);
    const supervisor = spawn(process.execPath, [supervisorFile], { stdio: ['ignore', 'pipe', 'pipe'] });
    let errors = '';
    supervisor.stderr.on('data', data => { errors += data; });
    let pids = [];
    try {
      const deadline = Date.now() + 4000;
      while (!fs.existsSync(pidFile) && Date.now() < deadline) await sleep(30);
      pids = JSON.parse(fs.readFileSync(pidFile, 'utf8'));
      assert.equal(pids.length, 2);
      await sleep(900); // At least one ownership sample before terminating the parent.
      // Reject before the outer runner times out so finally always executes.
      const exited = once(supervisor, 'exit', { signal: AbortSignal.timeout(5500) });
      if (mode === 'interrupt') supervisor.kill('SIGINT');
      assert.deepEqual(await exited, [mode === 'interrupt' ? 130 : 7, null], errors);
      await Promise.all(pids.map(assertReaped));
      pids = [];
    } finally {
      for (const pid of pids) { try { process.kill(pid, 'SIGKILL'); } catch {} }
      supervisor.kill('SIGKILL');
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
}

test('an immediately orphaned app is found by its real session token, leaving an untagged app running', { skip: process.platform === 'win32', timeout: 10000 }, async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'cockpit-dev-orphan-test-'));
  const executable = path.join(dir, 'ai-ide-tools');
  // A renamed multi-call /bin/sleep can exit immediately on Ubuntu. Use the
  // same runtime as this test, and verify readiness before testing cleanup.
  fs.copyFileSync(process.execPath, executable);
  fs.chmodSync(executable, 0o755);
  // A relocated Apple platform binary needs a local signature before it can run reliably.
  if (process.platform === 'darwin') execFileSync('codesign', ['--force', '--sign', '-', executable], { stdio: 'ignore' });
  const waitForParent = 'process.stdout.write("ready"); setTimeout(() => {}, 30000)';
  const unrelated = spawn(executable, ['-e', waitForParent], { stdio: ['ignore', 'pipe', 'inherit'] });
  const pidFile = path.join(dir, 'orphan.pid');
  const cliFile = path.join(dir, 'cli.cjs');
  const supervisorFile = path.join(dir, 'supervisor.cjs');
  fs.writeFileSync(cliFile, `
    const worker = require('node:child_process').spawn(${JSON.stringify(executable)}, ['-e', 'setTimeout(() => {}, 30000)'], { detached: true, stdio: 'ignore' });
    require('node:fs').writeFileSync(${JSON.stringify(pidFile)}, String(worker.pid));
    worker.unref(); process.exit(0);
  `);
  fs.writeFileSync(supervisorFile, `
    require(${JSON.stringify(require.resolve('./dev-process-session.cjs'))}).runDevCommand(process.execPath, [${JSON.stringify(cliFile)}])
      .then(code => { process.exitCode = code; });
  `);
  let orphanPid, supervisor;
  try {
    const [ready] = await once(unrelated.stdout, 'data', { signal: AbortSignal.timeout(2000) });
    assert.equal(ready.toString(), 'ready');
    supervisor = spawn(process.execPath, [supervisorFile], { stdio: 'ignore' });
    const [code, signal] = await once(supervisor, 'exit', { signal: AbortSignal.timeout(7000) });
    orphanPid = Number(fs.readFileSync(pidFile, 'utf8'));
    assert.deepEqual({ code, signal }, { code: 0, signal: null });
    await assertReaped(orphanPid);
    orphanPid = undefined;
    assert.equal(running(unrelated.pid), true);
  } finally {
    if (orphanPid) { try { process.kill(orphanPid, 'SIGKILL'); } catch {} }
    unrelated.kill('SIGKILL');
    supervisor?.kill('SIGKILL');
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
