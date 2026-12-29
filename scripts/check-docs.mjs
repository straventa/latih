// Runs the commands and the code of the README and the guides, as a reader
// would. Needs `latih` in target/debug, ports 3000 and 8520 free, for the
// Laravel guide, the library guide and the container steps also Docker, and for
// the library guide also Go, Java with Maven, and Rust.
//
//   node scripts/check-docs.mjs pages readme express laravel docker library
//
// Every code block is run or used. A comment before a block, not shown on the
// page, says how:
//
//   <!-- doc: file NAME -->        write the block to this file
//   <!-- doc: apply NAME -->       apply the block, a diff, to this file
//   <!-- doc: background URL -->   leave it running once URL answers
//   <!-- doc: exit N -->           it ends with this exit code
//   <!-- doc: as COMMAND -->       run this instead
//   <!-- doc: steps A, B -->       run the `run` steps of a workflow, but not A or B
//   <!-- doc: breaks A, B -->      with this diff undone, exactly these checks fail
//   <!-- doc: skip REASON -->      not run
//
// These stand alone:
//
//   <!-- doc: also COMMANDS -->    run what the text around it asks for
//   <!-- doc: stop -->             stop what runs in the background
//   <!-- doc: scenarios -->        the page has a heading for every scenario
//   <!-- doc: part NAME -->        what follows belongs to another part

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const guides = "docs/guides";
const PARTS = {
  readme: ["README.md"],
  docker: ["README.md"],
  express: [`${guides}/express.md`, `${guides}/github-actions.md`, `${guides}/fix-failed-checks.md`],
  laravel: [`${guides}/laravel.md`, `${guides}/github-actions.md`],
  library: [`${guides}/library.md`],
};
const LIMIT = 15 * 60_000;
// PHP and Composer in one image, the one php/check.sh uses.
const PHP_IMAGE = /composer_image=(\S+)/.exec(readFileSync(join(root, "php/check.sh"), "utf8"))[1];

/** The directives and code blocks of a page, in order. */
function read(page) {
  const text = readFileSync(join(root, page), "utf8");
  const found = [];
  let part = "";
  let directive = null;
  const pattern = /^<!-- doc: ([a-z]+)\s*([\s\S]*?)\s*-->$|^```(\w*)\n([\s\S]*?)^```$/gm;
  for (const match of text.matchAll(pattern)) {
    const [, verb, value, language, code] = match;
    const line = text.slice(0, match.index).split("\n").length;
    const at = `${page}:${line}`;
    if (verb === "part") {
      part = value;
    } else if (["also", "stop", "scenarios"].includes(verb)) {
      found.push({ at, part, verb, value });
    } else if (verb) {
      assert(!directive, `${at}: two directives for one block`);
      directive = { verb, value };
    } else {
      const shell = ["sh", "console"].includes(language);
      assert(directive || shell, `${at}: say what to do with this ${language || "plain"} block`);
      found.push({ at, part, verb: "run", value: "", ...directive, language, code });
      directive = null;
    }
  }
  assert(!directive, `${page}: a directive without a block`);
  return found;
}

/** What a diff turns into what: [before, after] of each part between `@@` lines. */
function changes(diff) {
  return diff.split(/^@@.*\n/m).filter((hunk) => hunk.trim()).map((hunk) => {
    const lines = hunk.split(/(?<=\n)/);
    const side = (sign) => lines.filter((l) => l[0] !== sign).map((l) => l.replace(/^[-+ ]/, "")).join("");
    return [side("+"), side("-")];
  });
}

function replaceOnce(text, from, to, at) {
  assert.equal(text.split(from).length, 2, `${at}: this must be there once:\n${from}`);
  return text.replace(from, () => to);
}

function portIsUsed(port) {
  return new Promise((done) => {
    const socket = connect(port, "127.0.0.1");
    socket.on("connect", () => done(true) || socket.destroy());
    socket.on("error", () => done(false));
  });
}

/** One reader: a folder, a shell that remembers its folder and variables, and programs left running. */
class Reader {
  constructor(name) {
    this.work = realpathSync(mkdtempSync(join(tmpdir(), "latih-docs-")));
    this.label = `latih-docs=${basename(this.work)}`;
    this.cwd = join(this.work, "home");
    this.env = { ...process.env, LATIH_DOCS: this.work, CLONE: root };
    this.learned = new Map(); // values on the page that differ each time
    this.running = [];
    mkdirSync(this.cwd);
    mkdirSync(join(this.work, "bin"));
    if (name === "laravel" || name === "library") this.addPhp();
    this.env.PATH = [join(this.work, "bin"), join(root, "target/debug"), process.env.PATH].join(":");
  }

  /** `php` and `composer` that run in a container, on the host's network. */
  addPhp() {
    for (const tool of ["php", "composer"]) {
      const file = join(this.work, "bin", tool);
      writeFileSync(
        file,
        `#!/bin/sh
exec docker run --rm --init --network host --label ${this.label} --user "$(id -u):$(id -g)" \\
  -v "${this.work}:${this.work}" -v "${root}:${root}:ro" -w "$PWD" \\
  -e COMPOSER_HOME=/tmp/composer -e PHP_CLI_SERVER_WORKERS \\
  -e SNAP_URL -e SNAP_CLIENT_ID -e SNAP_CLIENT_SECRET -e SNAP_PRIVATE_KEY_FILE \\
  -e SNAP_PROVIDER_KEY_FILE -e LATIH_TEST_ROUTES --entrypoint ${tool} ${PHP_IMAGE} "$@"
`,
      );
      chmodSync(file, 0o755);
    }
  }

  /** Waits until a container has the new text: on macOS it can see an old length. */
  async seen(name, text, at) {
    if (!existsSync(join(this.work, "bin/php"))) return;
    for (let tries = 0; tries < 30; tries++) {
      const inside = spawnSync("php", ["-r", "readfile($argv[1]);", name], { cwd: this.cwd, env: { ...this.env, PWD: this.cwd }, encoding: "utf8" });
      if (inside.stdout === text) return;
      console.log("  the container still has the old file");
      await new Promise((done) => setTimeout(done, 1000));
    }
    assert.fail(`${at}: the container never saw the change`);
  }

  /** The page's words, with this reader's paths and values. */
  mine(text) {
    let mine = text.replaceAll("/path/to/your/clone", root);
    for (const [shown, real] of this.learned) mine = mine.replaceAll(shown, real);
    return mine;
  }

  start(command, log) {
    const child = spawn("bash", ["-eo", "pipefail", "-c", command], {
      cwd: this.cwd,
      env: this.env,
      stdio: ["ignore", "pipe", "pipe"],
      detached: true, // its own group, to stop what it starts as well
    });
    const run = { child, out: "", err: "", command };
    run.ended = new Promise((done) => child.on("exit", (code) => done((run.code = code ?? -1))));
    run.closed = new Promise((done) => child.on("close", done));
    child.stdout.on("data", (d) => (run.out += d));
    child.stderr.on("data", (d) => (run.err += d));
    if (log) console.log(`  ${command.trim().split("\n").join("\n  ")}`);
    return run;
  }

  async end(run) {
    try {
      process.kill(-run.child.pid, "SIGTERM");
    } catch {} // It has ended.
    const late = setTimeout(() => process.kill(-run.child.pid, "SIGKILL"), 10_000);
    await run.ended;
    clearTimeout(late);
  }

  async run(command, { code = 0, at, quiet = false }) {
    const state = join(this.work, "state");
    const keep = `trap 'code=$?; pwd >"${state}"; env -0 >>"${state}"; exit $code' EXIT\nset -a\n`;
    const run = this.start(keep + this.mine(command));
    if (!quiet) console.log(`  ${this.mine(command).trim().split("\n").join("\n  ")}`);
    const timer = setTimeout(() => this.end(run), LIMIT);
    await run.ended;
    // A program it left behind can hold the pipes, so this does not wait long.
    await Promise.race([run.closed, new Promise((done) => setTimeout(done, 500))]);
    clearTimeout(timer);
    this.running.push(run); // Its group may still have programs.
    assert.equal(run.code, code, `${at}: exit code ${run.code}, not ${code}\n${run.out}${run.err}`);
    const [first, rest] = readFileSync(state, "utf8").split(/\n([\s\S]*)/);
    this.cwd = first;
    this.env = Object.fromEntries(rest.split("\0").filter(Boolean).map((v) => v.split(/=([\s\S]*)/, 2)));
    return run;
  }

  async background(command, url, at) {
    const run = this.start(this.mine(command), true);
    run.background = true;
    this.running.push(run);
    if (url.endsWith(":3000")) this.app = { command, url };
    for (const end = Date.now() + 120_000; ; ) {
      try {
        const answer = await fetch(url, { signal: AbortSignal.timeout(2000), redirect: "manual" });
        await answer.arrayBuffer(); // Left unread, it can crash Node when the server hangs up.
        return run;
      } catch {
        const failed = run.code !== undefined || Date.now() > end;
        assert(!failed, `${at}: nothing answers at ${url}\n${run.out}${run.err}`);
        await new Promise((done) => setTimeout(done, 200));
      }
    }
  }

  async stop() {
    for (const run of this.running.splice(0)) await this.end(run);
  }

  async close() {
    await this.stop();
    if (existsSync(join(this.work, "bin/php"))) {
      const left = spawnSync("docker", ["ps", "-aq", "--filter", `label=${this.label}`], { encoding: "utf8" });
      const ids = left.stdout.split("\n").filter(Boolean);
      if (ids.length) spawnSync("docker", ["rm", "-f", ...ids]);
    }
    rmSync(this.work, { recursive: true, force: true });
  }

  /** The output on the page is the real one, but for values that change. */
  compare(shown, real, at) {
    const random = /([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}|[A-Za-z0-9]{16,})/;
    const [a, b] = [shown, real].map((text) => text.replace(/[ \t]+$/gm, "").trim().split(random));
    a.forEach((part, i) => {
      if (i % 2 && /\d/.test(part) && b[i]) {
        this.learned.set(part, b[i]);
        a[i] = b[i];
      }
    });
    assert.equal(b.join(""), a.join(""), `${at}: the page shows another output`);
  }

  async console(step) {
    // `$ command`, with lines that go on after a backslash, then its output.
    const parts = step.code.split(/^\$ /m).slice(1);
    for (const part of parts) {
      const [, command, shown] = /^((?:.*\\\n)*.*\n)([\s\S]*)$/.exec(part);
      if (step.verb === "background") {
        const run = await this.background(command, step.value, step.at);
        this.compare(shown, run.out, step.at);
      } else {
        const code = step.verb === "exit" ? Number(step.value) : 0;
        const { out, err } = await this.run(command, { code, at: step.at });
        this.compare(shown, out + err, step.at);
      }
    }
  }

  /** The `run` steps of a workflow, one after another in one shell. */
  async steps({ code, value, at }) {
    const left = value.split(",").map((name) => name.trim()).filter(Boolean);
    const commands = [];
    for (const step of code.split(/^ {6}- /m).slice(1)) {
      const name = /^\s*name: (.*)$/m.exec(step)?.[1];
      const run = /^ *run: (?:\|\n((?: {10}.*\n|\n)*)|(.*)\n)/m.exec(step);
      if (left.includes(name)) left.splice(left.indexOf(name), 1);
      else if (run) commands.push((run[1] ?? run[2]).replace(/^ {10}/gm, ""));
    }
    assert.deepEqual(left, [], `${at}: no such step`);
    await this.run(commands.join("\n"), { at });
    await this.stop();
  }

  async failed(at) {
    const run = this.start("latih check --format json");
    await run.closed;
    assert(run.code === 0 || run.code === 1, `${at}: latih check did not finish\n${run.out}${run.err}`);
    const { results } = JSON.parse(run.out);
    return { all: results.map((r) => r.scenario), failed: results.filter((r) => r.status === "fail").map((r) => r.scenario) };
  }

  /** Puts a bug in the app, and sees that `latih check` finds exactly it. */
  async breaks({ code, value, at }) {
    await this.stop();
    const files = readdirSync(this.cwd).filter((f) => f.endsWith(".js"));
    const saved = new Map(files.map((f) => [f, readFileSync(join(this.cwd, f), "utf8")]));
    const broken = new Map(saved);
    for (const [bug, right] of changes(code)) {
      const file = files.find((f) => broken.get(f).includes(right));
      assert(file, `${at}: the app has no such lines:\n${right}`);
      broken.set(file, replaceOnce(broken.get(file), right, bug, at));
    }
    for (const [file, text] of broken) writeFileSync(join(this.cwd, file), text);
    rmSync(join(this.cwd, "shop.db"), { force: true });
    await this.background(this.app.command, this.app.url, at);
    const { failed } = await this.failed(at);
    await this.stop();
    for (const [file, text] of saved) writeFileSync(join(this.cwd, file), text);
    rmSync(join(this.cwd, "shop.db"), { force: true });
    assert.deepEqual(failed.sort(), value.split(",").map((s) => s.trim()).sort(), `${at}: other checks fail`);
  }

  async step(step) {
    const { verb, value, code, language, at } = step;
    const file = () => join(this.cwd, value);
    if (verb === "stop") return this.stop();
    if (verb === "skip") return;
    if (verb === "also" || verb === "as") return this.run(value, { at });
    if (verb === "file") {
      mkdirSync(dirname(file()), { recursive: true });
      return writeFileSync(file(), this.mine(code));
    }
    if (verb === "apply") {
      let text = readFileSync(file(), "utf8");
      for (const [before, after] of changes(code)) text = replaceOnce(text, before, after, at);
      writeFileSync(file(), text);
      return this.seen(value, text, at);
    }
    if (verb === "steps") return this.steps(step);
    if (verb === "breaks") return this.breaks(step);
    if (verb === "scenarios") {
      const page = readFileSync(join(root, at.split(":")[0]), "utf8");
      const names = [...page.matchAll(/^## `([a-z-]+)`$/gm)].map((m) => m[1]);
      await this.background(this.app.command, this.app.url, at);
      const { all } = await this.failed(at);
      await this.stop();
      return assert.deepEqual(names.sort(), all.sort(), `${at}: a heading for each scenario`);
    }
    if (language === "console") return this.console(step);
    if (verb === "background") return this.background(code, value, at);
    assert(["run", "exit"].includes(verb), `${at}: unknown directive ${verb}`);
    return this.run(code, { code: verb === "exit" ? Number(value) : 0, at });
  }
}

async function follow(part) {
  for (const port of [3000, 8520]) {
    assert(!(await portIsUsed(port)), `port ${port} is in use; stop that program first`);
  }
  const reader = new Reader(part);
  const interrupted = () => reader.close().finally(() => process.exit(130));
  process.once("SIGINT", interrupted).once("SIGTERM", interrupted);
  try {
    for (const page of PARTS[part]) {
      const all = read(page);
      // What is marked for this part, or else what has no mark.
      const own = all.some((step) => step.part === part) ? part : "";
      const steps = all.filter((step) => step.part === own);
      assert(steps.length, `${page} has nothing for ${part}`);
      for (const step of steps) {
        console.log(`${step.at} ${step.verb}`);
        await reader.step(step);
      }
    }
  } finally {
    process.off("SIGINT", interrupted).off("SIGTERM", interrupted);
    await reader.close();
  }
}

/** Translations show the same code, and links lead somewhere. */
function pages() {
  const code = (page) =>
    [...readFileSync(join(root, page), "utf8").matchAll(/^```(\w*)\n([\s\S]*?)^```$/gm)].map((m) => m[0]);
  const names = readdirSync(join(root, guides)).filter((f) => f.endsWith(".md"));
  assert.deepEqual(readdirSync(join(root, guides, "id")).sort(), names.sort(), "every guide is translated");
  for (const name of names) {
    assert.deepEqual(code(`${guides}/id/${name}`), code(`${guides}/${name}`), `${name}: the code differs`);
  }
  const english = code("README.md");
  for (const block of code("README.id.md")) {
    assert(english.includes(block), `README.id.md: not in README.md:\n${block}`);
  }

  const anchors = (page) =>
    [...readFileSync(page, "utf8").matchAll(/^#+ (.*)$/gm)].map((m) =>
      m[1].toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, "").trim().replace(/\s/g, "-"),
    );
  const all = ["README.md", "README.id.md", ...names.flatMap((n) => [`${guides}/${n}`, `${guides}/id/${n}`])];
  for (const page of all) {
    const text = readFileSync(join(root, page), "utf8").replace(/^```[\s\S]*?^```$/gm, "");
    for (const [, link] of text.matchAll(/\]\(([^)]+)\)/g)) {
      if (/^https?:/.test(link)) continue;
      const [path, anchor] = link.split("#");
      const target = path ? resolve(root, dirname(page), path) : join(root, page);
      assert(existsSync(target), `${page}: no file for the link ${link}`);
      if (anchor) assert(anchors(target).includes(anchor), `${page}: no heading for the link ${link}`);
    }
  }
}

const chosen = process.argv.slice(2);
const known = ["pages", ...Object.keys(PARTS)];
if (!chosen.length || chosen.some((part) => !known.includes(part))) {
  console.error(`usage: node scripts/check-docs.mjs ${known.join(" ")}`);
  process.exit(2);
}
for (const part of chosen) {
  console.log(`== ${part}`);
  try {
    await (part === "pages" ? pages() : follow(part));
  } catch (error) {
    console.error(error instanceof assert.AssertionError ? error.message : error);
    process.exit(1);
  }
}
console.log("docs: all checks passed");
