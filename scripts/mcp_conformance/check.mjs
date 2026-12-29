// The check `mcp-conformance` (TST-3.3): the official conformance suite and a client built with an
// official SDK, against the MCP door of a replica.
//
// The test `tests/mcp_conformance.rs` of `accipiter-program` starts it. It listens as the proxy of
// the suite and writes its port, so that the door can admit its origin. Then it reads one line of
// JSON: the address of the door, the token, and a question that the door answers and one that it
// refuses. The token arrives there and nowhere else, and nothing here writes it.
import { spawn } from "node:child_process";
import { once } from "node:events";
import { rm } from "node:fs/promises";
import http from "node:http";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";

import { sdkClient } from "./client.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const SUITE = path.join(HERE, "node_modules", "@modelcontextprotocol", "conformance", "dist", "index.js");
// The scenarios of 2026-07-28 that a server with tools alone can run (TST-3.3).
const SCENARIOS = [
  "server-stateless",
  "tools-list",
  "caching",
  "dns-rebinding-protection",
  "http-header-validation",
];
const VERSION = "2026-07-28";

/// The suite sends no token: this adds it to each request and changes nothing else, so the door
/// sees the `Host`, the `Origin` and every other header of the suite.
function proxy(target) {
  return http.createServer((request, response) => {
    const headers = [...request.rawHeaders, "Authorization", `Bearer ${target.token}`];
    const door = new URL(target.door);
    const forwarded = http.request(
      { host: door.hostname, port: door.port, path: request.url, method: request.method, headers },
      (answer) => {
        response.writeHead(answer.statusCode, answer.rawHeaders);
        answer.pipe(response);
      },
    );
    forwarded.on("error", () => response.destroy());
    response.on("close", () => forwarded.destroy());
    request.pipe(forwarded);
  });
}

/// Runs one scenario of the suite; gives whether it passed and what it wrote.
async function scenario(name, port) {
  const suite = spawn(process.execPath, [
    SUITE, "server", "--url", `http://localhost:${port}/mcp`, "--scenario", name,
    "--spec-version", VERSION, "--expected-failures", path.join(HERE, "expected-failures.yaml"),
    "--output-dir", path.join(HERE, "results", name),
  ], { cwd: HERE, stdio: ["ignore", "pipe", "pipe"] });
  const written = [];
  suite.stdout.on("data", (part) => written.push(part));
  suite.stderr.on("data", (part) => written.push(part));
  const [status] = await once(suite, "close");
  const text = Buffer.concat(written).toString();
  // A scenario that the suite leaves out, or that checks nothing, ends with 0 too.
  const checked = /Passed: [1-9]\d*\//.test(text);
  return { name, passed: status === 0 && checked, text };
}

const target = {};
const server = proxy(target);
server.listen(0, "localhost");
await once(server, "listening");
const { port } = server.address();
console.log(`port ${port}`);

const [line] = await once(readline.createInterface({ input: process.stdin }), "line");
Object.assign(target, JSON.parse(line));
await rm(path.join(HERE, "results"), { recursive: true, force: true });

const outcomes = await Promise.all([
  ...SCENARIOS.map((name) => scenario(name, port)),
  sdkClient(target).then(
    () => ({ name: "client of the official SDK", passed: true }),
    (error) => ({ name: "client of the official SDK", passed: false, text: error.stack }),
  ),
]);
server.close();
server.closeAllConnections();
for (const { name, passed, text } of outcomes) {
  console.log(passed ? `ok ${name}` : `FAIL ${name}\n${text}`);
}
const status = outcomes.every(({ passed }) => passed) ? 0 : 1;
// Only once all is written: to exit before cuts what is still going to a pipe.
process.stdout.write("", () => process.exit(status));
