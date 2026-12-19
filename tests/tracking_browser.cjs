// Run against a fresh, isolated test instance only.
const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict");
(async () => {
  const port = Number(process.env.RADAR_TEST_PORT);
  assert(port > 0 && port < 65536);
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_PATH,
  });
  try {
    const page = await browser.newPage({
      viewport: { width: 375, height: 812 },
    });
    page.setDefaultTimeout(5500);
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.goto("http://127.0.0.1:" + port);
    const pass = require("node:crypto").randomBytes(18).toString("hex");
    for (const field of ["password", "confirm"])
      await page.fill("#welcomeForm [name=" + field + "]", pass);
    await page.click("#welcomeForm button[type=submit]");
    await page.click("button[name=csv]");
    await page.click("#addWelcomeChannel + button");
    await page.click("[data-view=more]");
    await page.click("[data-act=addWatch]");
    await page.fill("#entry [name=name]", "Sealed Genesis Terminal");
    await page.selectOption("#entry [name=category]", "terminal");
    await page.click("#entry button.primary");
    const entry = page.locator("#watches [data-act=watch]").last();
    await page.waitForSelector("#watches :text('Sealed Genesis Terminal')");
    assert.match(await page.innerText("#watches"), /密封终端 · 每日采样/);
    await entry.click();
    await page.selectOption("#entry [name=mode]", "fast");
    await page.click("#entry button.primary");
    await page.waitForSelector("#watches :text('密封终端 · 高频采集')");
    await entry.click();
    await page.selectOption("#entry [name=mode]", "auto");
    await page.click("#entry button.primary");
    await page.waitForSelector("#watches :text('密封终端 · 自动 · 高频采集')");
    const daily = await page.evaluate(async () =>
      api("items/37/history?days=30&daily=true"),
    );
    assert.equal(daily.daily, true);
    assert.equal(daily.end - daily.start, 29);
    await page.route("**/history?*daily=true", (r) =>
      r.fulfill({
        json: {
          daily: true,
          start: 20500,
          end: 20506,
          points: [20500, 20501, 20502, 20504].map((day) => ({
            day,
            at: day * 86400,
            median: day - 20490,
            sold: 0,
          })),
        },
      }),
    );
    await page.click("[data-view=home]");
    await page.selectOption("#seriesMode", "median");
    await page.locator("#plot").scrollIntoViewIfNeeded();
    await page.waitForSelector("#plot svg path");
    const path = await page.getAttribute("#plot svg path", "d");
    assert.equal(path.match(/M/g).length, 2);
    assert.equal(path.match(/L/g).length, 2);
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    assert.deepEqual(errors, []);
    console.log("Tracking, frequency change and daily chart gaps OK");
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
