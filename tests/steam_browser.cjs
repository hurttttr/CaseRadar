// Run only against an isolated instance with onboarding complete and the default watchlist.
const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict");
(async () => {
  const port = Number(process.env.RADAR_TEST_PORT);
  assert(port > 0 && port < 65536 && process.env.RADAR_TEST_PASSWORD);
  const origin = "http://127.0.0.1:" + port;
  const browser = await chromium.launch({
    executablePath: process.env.CHROME_PATH,
  });
  try {
    const p = await browser.newPage({ viewport: { width: 360, height: 800 } }),
      errors = [];
    p.on("pageerror", (e) => errors.push(e.message));
    p.setDefaultTimeout(6000);
    await p.route("**/api/items/*/history?*", (route) => {
      const end = Math.floor(Date.now() / 1000);
      const points = [7.2, 7.0, 6.95].map((v, j) => ({
        at: end - 300 * (2 - j),
        segment: 1,
        prices: { C5: { cost: 41, part: 1 } },
        bid: 67,
        best: { cost: 41, net: 59, ratio: v.toFixed(2), platform: "C5" },
      }));
      return route.fulfill({
        json: {
          estimated: true,
          start: end - 86400,
          end,
          samples: 3,
          valid: 3,
          points,
        },
      });
    });
    await p.goto(origin + "/");
    await p.fill("#password", process.env.RADAR_TEST_PASSWORD);
    await p.click("#login button");
    await p.waitForSelector("#app");
    assert.equal(await p.locator("#quotes .entry").count(), 36);
    const fit = async () =>
      assert(
        await p.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
      );
    await fit();
    await p.click("[data-view=market]");
    assert.match(await p.innerText("#steamProgress"), /自动查询/);
    assert.match(await p.innerText("#quotes"), /C5/);
    assert(!/缺 Steam 求购/.test(await p.innerText("#quotes")));
    await fit();
    // Wait for the page timer. No refresh click or explicit checkUpdate call.
    await p.route("**/api/dashboard", async (route) => {
      const response = await route.fetch();
      const snapshot = await response.json();
      const product = snapshot.items[0];
      product.direct = {
        currency: "USD",
        bid: 10,
        cny: 67,
        net: 59,
        at: snapshot.now,
      };
      product.quotes = [{ platform: "C5", ask: 40, fee: 1, at: snapshot.now }];
      product.choices = [
        {
          platform: "C5",
          cost: 41,
          net: 59,
          ratio: "6.95",
          expires: snapshot.now + 899,
          hit: true,
        },
      ];
      const url = "https://www.c5game.com/csgo/1229154709812346880/item/sell";
      product.links = { C5: url };
      snapshot.items[1].volume = 5000;
      snapshot.source.alerts = [
        {
          id: 1,
          at: snapshot.now,
          name: product.name,
          snapshot: {
            source: "steam-direct",
            best: { ...product.choices[0], url },
          },
        },
      ];
      await route.fulfill({ json: snapshot });
    });
    await p
      .locator("#quotes .entry")
      .filter({ hasText: "6.95 折" })
      .first()
      .waitFor({ timeout: 22000 });
    assert.match(await p.innerText("#quotes"), /¥0\.67 \/ ¥0\.59/);
    await fit();
    assert.match(await p.innerText("#dealNotice"), /6.95 折/);
    assert.match(
      await p.getAttribute("#dealNotice a", "href"),
      /1229154709812346880/,
    );
    await p.click("#filters");
    await p.selectOption("#ranking", "volume");
    await p.click("#done");
    assert.match(
      await p.locator("#quotes .entry").first().innerText(),
      /5,000/,
    );
    await p.locator("#plot").scrollIntoViewIfNeeded();
    await p.waitForSelector("#plot svg");
    assert.match(await p.innerText("#plot"), /6.95 折/);
    await p.unroute("**/api/dashboard");
    await p.click("[data-view=report]");
    await fit();
    assert(!(await p.isVisible("#analysisFilters")));
    await p.click(".reportDetails > summary");
    await p.waitForSelector("#analysisFilters");
    await p.click("[data-view=stock]");
    await fit();
    const url = new URL(await p.evaluate(() => api("steam/login", {})));
    assert.equal(url.host, "steamcommunity.com");
    const callback = url.searchParams.get("openid.return_to");
    assert.equal(new URL(callback).origin, origin);
    assert.equal(
      await p.evaluate(() =>
        api("steam/verify", {}).then(
          () => true,
          () => false,
        ),
      ),
      false,
    );
    await p.route("**/api/steam/verify", (r) =>
      r.fulfill({ json: "76561198000000000" }),
    );
    await p.route("**/api/steam/inventory", (r) =>
      r.fulfill({
        json: {
          id: "76561198000000000",
          items: [
            {
              name: "Dreams & Nightmares Case",
              qty: 3,
              sellable: 2,
              commodity: true,
            },
            { name: "Locked", qty: 1, sellable: 0 },
          ],
          at: 1797609820,
        },
      }),
    );
    await p.goto(callback);
    await p.waitForSelector('a[href*="multisell"]');
    await fit();
    assert.equal(
      new URL(
        await p.getAttribute('a[href*="multisell"]', "href"),
      ).searchParams.get("items[]"),
      "Dreams & Nightmares Case",
    );
    await p.click("[data-act=steamUnlink]");
    await p.waitForSelector("[data-act=steamLogin]");
    assert.deepEqual(errors, []);
    console.log("ok");
  } finally {
    await browser.close();
  }
})();
