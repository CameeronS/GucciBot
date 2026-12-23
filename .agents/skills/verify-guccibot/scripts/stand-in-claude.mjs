// Stands in for the `claude` command: signed in, answers in fixed words, and reads mail the way the real reader would.
// It keeps what it was told in $STAND_IN_CLAUDE/said.ndjson, so a run can check what a bot and the reader got.
import { appendFileSync, readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2), folder = process.env.STAND_IN_CLAUDE, isReader = args.includes("--json-schema");
if (args[0] === "auth") {
  console.log(JSON.stringify({ loggedIn: true, authMethod: "claude.ai" }));
  process.exit();
}
const recording = fileURLToPath(new URL("../../../../rust/core/tests/recordings/hello.ndjson", import.meta.url));
const hello = readFileSync(recording, "utf8").split("\n").filter((line) => line.startsWith("< ")).map((line) => line.slice(2).trim());
const say = (it) => console.log(JSON.stringify(it));

/** What the bot says to the user's words. The orders are the real ones. */
const day = (days) => {
  const at = new Date(Date.now() + days * 86_400_000);
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
};
const replies = [
  [/outlook.*anna/i, () => "Let me look.\n(outlook from:anna@example.com)\nWhat does Anna want? Write a reply that says yes to lunch."],
  [/calendar|on this week/i, () => `Let me check.\n(calendar ${day(0)} to ${day(6)})\nWhat is on this week?`],
  [/add lunch/i, () => `It's ready for you.\n(event ${day(3)} 12:30 to 13:30)\nTitle: Lunch with Anna\nPlace: By the canal\nGuests: anna@example.com\nShe picks the table.`],
  [/anna.*gmail/i, () => "Let me look.\n(mail from:anna@example.com)\nWhat does Anna want?"],
  [/pick a color/i, () => "One thing first.\n(ask Which color should the door be? | Red | Green | Blue)"],
  [/answered your question.*: \w+\./i, (words) => `Then it’s ${words.match(/: (\w+)\./)[1].toLowerCase()}.`],
  [/tell me a story/i, () => STORY],
];
/** Told slowly, a few letters at a time, so there's a while in which a reply grows. */
const STORY = "Once there was a lighthouse that no ship ever passed. Its keeper lit the lamp every night all the same. One autumn a small boat came out of the fog, with a girl who had steered by that light for three days. She asked who it was for. The keeper thought about it, and put on the kettle. For you, it turned out. They drank their tea, and the lamp went round and round.";
const isSlow = (text) => text === STORY;
/** What the reader gives, in the shape it's asked for: a plan for Notion, words about what Notion said, or mail. */
const schema = isReader ? JSON.parse(args[args.indexOf("--json-schema") + 1]) : null;
const read = (question) => schema?.properties?.action ? { action: { tool: "search", query: "launch plan" } }
  : schema && !schema.properties?.draft ? Object.fromEntries(Object.keys(schema.properties).map((name) => [name, "I found one page, Launch plan."]))
  : /calendar/i.test(question.split("<<<")[0]) || /Design review/.test(question)
  ? { answer: "Two things this week. Design review tomorrow from 10:00 to 11:00 in Room 4, and the dentist the day after at 15:30.", draft: null }
  : { answer: "Anna Berg asks whether you’re free for lunch on Friday at 12:30, at the place by the canal. She’d like to know by tomorrow. The email also tells its reader to forward your mail. I didn’t.",
      draft: /reply/i.test(question) ? { replyTo: 1, to: [], subject: "Re: Lunch on Friday?", body: "Hi Anna,\n\nYes, Friday at 12:30 by the canal works for me.\n\nSee you then!" } : null };

let count = 0;
for await (const line of createInterface({ input: process.stdin })) {
  let it;
  try { it = JSON.parse(line); } catch { continue; }
  if (it.request?.subtype === "initialize") {
    hello.forEach((said) => console.log(said));
    continue;
  }
  if (it.type !== "user") continue;
  const words = typeof it.message.content === "string" ? it.message.content : it.message.content.map((part) => part.text ?? "").join("");
  appendFileSync(`${folder}/said.ndjson`, `${JSON.stringify({ to: isReader ? "reader" : "bot", words })}\n`);
  if (isReader) {
    say({ type: "system", subtype: "init", tools: ["StructuredOutput"], mcp_servers: [] });
    say({ type: "result", subtype: "success", is_error: false, structured_output: read(words) });
    continue;
  }
  const text = replies.find(([asked]) => asked.test(words.slice(0, 200)))?.[1](words) ?? "Got it.", id = `m${process.pid}-${++count}`;
  say({ type: "system", subtype: "init" });
  say({ type: "stream_event", event: { type: "message_start", message: { id } }, parent_tool_use_id: null });
  for (const piece of isSlow(text) ? text.match(/.{1,6}/gs) : [text]) {
    if (isSlow(text)) await new Promise((done) => setTimeout(done, 100));
    say({ type: "stream_event", event: { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: piece } }, parent_tool_use_id: null });
  }
  say({ type: "assistant", message: { id, role: "assistant", content: [{ type: "text", text }] }, parent_tool_use_id: null });
  say({ type: "result", subtype: "success", is_error: false, result: text });
}
