// Runs the relay on this computer, with its own wrangler.toml and without any account: `node test/serve.mjs`. It prints
// its address and stops when its input ends, so it never outlives the test that started it.
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

process.env.WRANGLER_SEND_METRICS = "false";
process.env.WRANGLER_LOG ??= "error";
// Whatever sign-in this computer has isn't ours to use, and its settings aren't ours to change.
delete process.env.CLOUDFLARE_API_TOKEN;
process.env.XDG_CONFIG_HOME = join(tmpdir(), "guccibot-relay-test");
const { unstable_startWorker } = await import("wrangler");

export async function serve(vars = {}) {
  const worker = await unstable_startWorker({
    config: fileURLToPath(new URL("../wrangler.toml", import.meta.url)),
    bindings: Object.fromEntries(Object.entries(vars).map(([name, value]) => [name, { type: "json", value }])),
    dev: { server: { hostname: "127.0.0.1", port: 0 }, inspector: false, persist: false, watch: false, remote: false },
  });
  await worker.ready;
  return { url: (await worker.url).origin, stop: () => worker.dispose() };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const vars = JSON.parse(process.argv[2] ?? "{}");
  const { url, stop } = await serve(vars);
  console.log(url);
  process.stdin.resume().on("end", async () => {
    await stop();
    process.exit();
  });
}
