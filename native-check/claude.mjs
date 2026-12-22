// Stands in for the `claude` command: signed in, answers every message, and writes down what the app sent it.
import { appendFileSync, readFileSync } from "node:fs";
import { createInterface } from "node:readline";
const args = process.argv.slice(2), dir = process.env.RIG;
if (args[0] === "auth") { console.log(JSON.stringify({ loggedIn: true, authMethod: "claude.ai" })); process.exit(); }
const hello = readFileSync(process.env.RIG_HELLO, "utf8").split("\n").filter((l) => l.startsWith("< ")).map((l) => l.slice(2).trim());
let n = 0;
const say = (it) => console.log(JSON.stringify(it));
for await (const line of createInterface({ input: process.stdin })) {
  appendFileSync(`${dir}/claude.said`, line + "\n");
  let it; try { it = JSON.parse(line); } catch { continue; }
  if (it.request?.subtype === "initialize") hello.forEach((l) => console.log(l));
  else if (it.type === "user") {
    const text = "Got it. I’ll set that up.";
    say({ type: "system", subtype: "init" });
    say({ type: "stream_event", event: { type: "message_start", message: { id: `m${process.pid}-${++n}` } }, parent_tool_use_id: null });
    say({ type: "stream_event", event: { type: "content_block_delta", index: 0, delta: { type: "text_delta", text } }, parent_tool_use_id: null });
    say({ type: "result", subtype: "success", is_error: false, result: text });
  }
}
