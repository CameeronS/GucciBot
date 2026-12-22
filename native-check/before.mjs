import { open, sentence, sleep } from "./rig.mjs";
const S = process.env.SCRATCH, a = await open(S + "/app-before", "before", 9411);
try {
  await a.until("composer", `!!${a.F} && !document.querySelector(".opening")`);
  await a.send("Emulation.setDeviceMetricsOverride", { width: 1000, height: 640, deviceScaleFactor: 2, mobile: false });
  await sleep(4000);
  await a.clear();
  await a.type("/", 60); await sleep(1200);
  console.log("start /", JSON.stringify(await a.state()));
  await a.shot(S + "/proof/before-start.png");
  await a.clear();
  await a.record(); await sleep(400);
  await a.type(sentence, 35); await sleep(1800);
  console.log("sentence", JSON.stringify(await a.state()));
  await a.shot(S + "/proof/before-sentence.png");
  console.log("frames", await a.save(S + "/proof/before"));
} catch (e) { console.log(e); await a.shot(S + "/proof/before-fail.png"); }
await a.close(); process.exit();
