// A client built with an official SDK of tier 1, as the maker of an assistant writes it (TST-3.3):
// it lists the tools, asks a question and reads the error of one that is refused.
import assert from "node:assert/strict";

import { Client, StreamableHTTPClientTransport } from "@modelcontextprotocol/client";

const VERSION = "2026-07-28";

/// The result of the tool `query`. The SDK itself compares `structuredContent` with the
/// `outputSchema` that the tool declares, and throws when they differ.
async function ask(client, question) {
  const result = await client.callTool({ name: "query", arguments: question });
  assert.equal(result.content.length, 1);
  assert.deepEqual(JSON.parse(result.content[0].text), result.structuredContent);
  return result;
}

/// Runs the client against the door of `target`; throws at the first difference.
export async function sdkClient({ door, token, question, rows, refused, code }) {
  const client = new Client(
    { name: "accipiter-check", version: "0.0.0" },
    { versionNegotiation: { mode: { pin: VERSION } } },
  );
  await client.connect(new StreamableHTTPClientTransport(new URL(door), {
    requestInit: { headers: { Authorization: `Bearer ${token}` } },
  }));
  try {
    assert.equal(client.getServerVersion().name, "accipiter");
    const { tools } = await client.listTools();
    const names = tools.map(({ name }) => name);
    assert.ok(names.includes("query") && names.includes("list_catalog"), names.join(" "));
    assert.ok(tools.every(({ annotations }) => annotations.readOnlyHint));

    const answered = await ask(client, question);
    assert.ok(!answered.isError, answered.content[0].text);
    assert.deepEqual(answered.structuredContent.rows, rows);

    const error = await ask(client, refused);
    assert.equal(error.isError, true);
    assert.equal(error.structuredContent.code, code);
  } finally {
    await client.close();
  }
}
