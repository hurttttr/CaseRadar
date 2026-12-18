// Isolated fixture only. Run against the loopback test instance on 18766.
const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict");
(async () => {
  const browser = await chromium.launch({
    executablePath: "C:/Program Files/Google/Chrome/Application/chrome.exe",
  });
  try {
    const p = await browser.newPage({
      viewport: { width: 360, height: 800 },
      hasTouch: true,
    });
    const errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    p.setDefaultTimeout(4000);
    await p.goto("http://127.0.0.1:18766/");
    assert.equal(
      await p.evaluate(async () => (await fetch("/api/validation")).status),
      401,
    );
    await p.fill("#password", "temp-m6-test-only");
    await p.click("#login button");
    await p.tap("[data-act=detail]");
    assert.match(await p.innerText("#body"), /返回零价/);
    await p.tap("[data-act=manualQuote]");
    for (const [k, v] of Object.entries({
      ask: "1.08",
      fee: "0",
      bid: "1.84",
      net: "1.99",
    }))
      await p.fill("[name=" + k + "]", v);
    await p.check("[name=confirmed]");
    assert(await p.evaluate(() => modal.scrollWidth <= modal.clientWidth));
    await p.tap("#entry .primary");
    await p.waitForSelector('#error:has-text("超过")');
    await p.fill("[name=net]", "1.60");
    await p.tap("#entry .primary");
    await p.waitForSelector(".checkResult");
    assert.match(await p.innerText("#body"), /6.75 折/);
    await p.tap("[data-act=validation]");
    await p.waitForSelector("#exportChecks");
    assert.match(await p.innerText("#body"), /人工核对 1 次/);
    const download = p.waitForEvent("download");
    await p.tap("#exportChecks");
    assert.equal((await download).suggestedFilename(), "price-checks.csv");
    await p.keyboard.press("Escape");
    await p.tap("#hide");
    await p.locator("[data-act=source]").first().tap();
    await p.tap("[data-act=validation]");
    await p.tap("#validationReport summary");
    assert(!/¥/.test(await p.innerText("#body")));
    assert(await p.evaluate(() => modal.scrollWidth <= modal.clientWidth));
    assert.equal(
      await p.evaluate(
        async () =>
          (
            await fetch("/api/validation", {
              method: "POST",
              headers: { "content-type": "application/json" },
              body: "{}",
            })
          ).status,
      ),
      403,
    );
    assert.deepEqual(errors, []);
    console.log("M6 UI passed");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
