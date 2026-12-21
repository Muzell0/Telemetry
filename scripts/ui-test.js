// Opens every page of the demo UI in Chromium at two window sizes and fails on
// script errors, console errors or sideways overflow. Also checks a few flows.
// Run: node scripts/ui-test.js   (needs the playwright package and its Chromium)
const path = require("path");
const { chromium } = require("playwright");

const url = "file://" + path.resolve(__dirname, "../src/index.html");

(async () => {
  const b = await chromium.launch();
  const errs = [];
  for (const vp of [{ width: 1280, height: 860, tag: "big" }, { width: 980, height: 660, tag: "small" }]) {
    const p = await b.newPage({ viewport: { width: vp.width, height: vp.height } });
    p.on("pageerror", (e) => errs.push(`${vp.tag}: ${e.message}`));
    p.on("console", (m) => m.type() === "error" && errs.push(`${vp.tag}: ${m.text()}`));
    await p.goto(url);
    await p.waitForTimeout(1200);
    const pages = await p.evaluate(() => GROUPS.flatMap((g) => g.pages.map((x) => x[0])));
    for (const pg of pages) {
      await p.evaluate((pg) => go(pg), pg);
      await p.waitForTimeout(pg === "updates" ? 2000 : 1000);
      if (await p.$eval("main", (m) => m.scrollWidth > m.clientWidth + 1)) errs.push(`${vp.tag} ${pg}: sideways overflow`);
    }
    await p.evaluate(() => go("space"));
    await p.waitForTimeout(500);
    await p.click('[data-drive="C:"]');
    await p.waitForTimeout(2600);
    if (!(await p.$eval("#sp-results", (e) => !e.classList.contains("hidden")))) errs.push(`${vp.tag}: space map did not finish`);
    await p.evaluate(() => go("uninstall"));
    await p.waitForTimeout(1500);
    if ((await p.$$(".prog-row")).length < 5) errs.push(`${vp.tag}: uninstall list empty`);
    await p.evaluate(() => go("problems"));
    await p.waitForTimeout(1500);
    if (!(await p.textContent("#pb-body")).includes("Graphics driver")) errs.push(`${vp.tag}: no graphics driver card`);
    await p.evaluate(() => go("gaming"));
    await p.waitForTimeout(1500);
    if (!/of \d/.test(await p.textContent("#gr-body"))) errs.push(`${vp.tag}: gaming checklist missing`);
    await p.evaluate(() => go("uninstall"));
    await p.waitForTimeout(1000);
    if (!(await p.textContent("#vd-card")).includes("ARMOURY")) errs.push(`${vp.tag}: vendor apps card missing`);
    console.log(`${vp.tag}: ${pages.length} pages`);
    await p.close();
  }

  // Previews that need an address flag.
  const p = await b.newPage();
  p.on("pageerror", (e) => errs.push(`flags: ${e.message}`));
  await p.goto(url + "#mixedram-news");
  await p.waitForTimeout(1500);
  if (!(await p.isVisible("#modal")) || !(await p.textContent("#modal-title")).includes("What's new")) errs.push("what's new popup did not show");
  await p.click("#modal-no");
  await p.evaluate(() => go("specs"));
  await p.waitForTimeout(1500);
  if (!(await p.textContent("#page-specs")).includes("don't match")) errs.push("mixed RAM note missing");
  // Change history: flip a privacy switch, then undo it from Settings.
  await p.goto(url); await p.reload(); await p.waitForTimeout(1200);
  await p.evaluate(() => go("privacy")); await p.waitForTimeout(1200);
  const pv = await p.$eval("[data-pv]", (e) => ({ id: e.dataset.pv, on: e.checked }));
  await p.click(`[data-pv="${pv.id}"]`); await p.waitForTimeout(800);
  await p.evaluate(() => go("settings")); await p.waitForTimeout(800);
  if (!(await p.$("[data-undo]"))) errs.push("change history: no Undo button");
  else {
    await p.click("[data-undo]"); await p.waitForTimeout(800);
    await p.evaluate(() => go("privacy")); await p.waitForTimeout(1200);
    if ((await p.$eval(`[data-pv="${pv.id}"]`, (e) => e.checked)) !== pv.on) errs.push("change history: Undo didn't put the switch back");
  }
  // Recordings card.
  await p.evaluate(() => go("space")); await p.waitForTimeout(800);
  await p.click("#rc-go"); await p.waitForTimeout(1500);
  if (!(await p.textContent("#rc-body")).includes("Medal")) errs.push("recordings card empty");
  // First launch tour.
  await p.goto(url + "#tour"); await p.reload(); await p.waitForTimeout(1200);
  if (!(await p.textContent("#modal-title")).includes("Welcome")) errs.push("tour did not show");
  await b.close();

  if (errs.length) {
    console.log("FAILED:\n" + errs.join("\n"));
    process.exit(1);
  }
  console.log("All pages fine, no errors.");
})();
