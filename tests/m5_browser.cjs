const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict"),
  fs = require("node:fs");
const url = "http://127.0.0.1:18765/";
(async () => {
  const browser = await chromium.launch({
    executablePath: "C:/Program Files/Google/Chrome/Application/chrome.exe",
  });
  try {
    console.log(browser.version());
    const ctx = await browser.newContext({
      viewport: { width: 1366, height: 768 },
      hasTouch: true,
    });
    const p = await ctx.newPage();
    const errors = [];
    p.on("pageerror", (e) => {
      console.error(e);
      errors.push(e.message);
    });
    p.setDefaultTimeout(5000);
    await p.goto(url);
    await p.fill("#password", fs.readFileSync(".dev/m5-pass", "utf8").trim());
    await p.click("#login button");
    await p.waitForSelector("#plot svg");
    if (process.argv.includes("--bench")) {
      const stats = (arr, p) =>
        +arr
          .slice()
          .sort((a, b) => a - b)
          [Math.ceil(p * arr.length) - 1].toFixed(1);
      await p.addInitScript(() => {
        window.metrics = { lcp: 0, cls: 0 };
        new PerformanceObserver((list) => {
          for (let e of list.getEntries()) metrics.lcp = e.startTime;
        }).observe({ type: "largest-contentful-paint", buffered: true });
        new PerformanceObserver((list) => {
          for (let e of list.getEntries())
            if (!e.hadRecentInput) metrics.cls += e.value;
        }).observe({ type: "layout-shift", buffered: true });
        window.tick = () =>
          new Promise((r) =>
            requestAnimationFrame(() => requestAnimationFrame(r)),
          );
      });
      const cdp = await ctx.newCDPSession(p);
      await cdp.send("Network.enable");
      await cdp.send("Network.setCacheDisabled", { cacheDisabled: true });
      for (let [width, height] of [
        [1366, 768],
        [390, 844],
      ]) {
        await p.setViewportSize({ width, height });
        const visits = [];
        for (let i = 0; i < 30; i++) {
          await p.reload();
          await p.waitForSelector(".entry");
          if (width > 500) await p.waitForSelector("#plot svg");
          await p.evaluate(() => tick());
          await p.waitForTimeout(100);
          visits.push(
            await p.evaluate(() => ({
              ...metrics,
              bytes: [
                ...performance.getEntriesByType("navigation"),
                ...performance.getEntriesByType("resource"),
              ]
                .filter((e) => !e.name.includes("/api/"))
                .reduce((s, e) => s + e.encodedBodySize, 0),
            })),
          );
        }
        console.log(
          width,
          "cold",
          stats(
            visits.map((x) => x.lcp),
            0.75,
          ),
          Math.max(...visits.map((x) => x.cls)),
          visits[0].bytes,
        );
        for (const key of ["search", "filter", "detail"]) {
          const times = await p.evaluate(async (key) => {
            const a = [];
            document.querySelector(".entry").scrollIntoView();
            for (let i = 0; i < 50; i++) {
              const t = performance.now();
              if (key === "detail")
                document.querySelector("[data-act=detail]").click();
              else {
                const node = document.querySelector(
                  key === "search" ? "#search" : "#category",
                );
                node.value = i % 2 ? "" : key === "search" ? "02" : "case";
                node.dispatchEvent(new Event("input"));
              }
              const sync = performance.now() - t;
              await tick();
              a.push([sync, performance.now() - t]);
              if (key === "detail") {
                document.querySelector("#close").click();
                await tick();
              }
            }
            return a;
          }, key);
          console.log(
            width,
            key,
            stats(
              times.map((t) => t[0]),
              0.95,
            ),
            stats(
              times.map((t) => t[1]),
              0.75,
            ),
          );
        }
        await p.locator("#trend").scrollIntoViewIfNeeded();
        await p.waitForSelector("#plot svg");
        for (const days of [30, 365]) {
          const times = await p.evaluate(async (days) => {
            const a = [];
            document.getElementById("days").value = days;
            for (let i = 0; i < 20; i++) {
              const start = performance.now();
              const select = document.querySelector("#pick");
              select.value = i + 2;
              select.dispatchEvent(new Event("change"));
              while (!document.querySelector("#plot svg")) {
                if (performance.now() - start > 4000) throw Error("timeout");
                await tick();
              }
              await tick();
              a.push(performance.now() - start);
            }
            return a;
          }, days);
          console.log(width, days, stats(times, 0.95));
        }
        const frames = await p.evaluate(async () => {
          const f = [],
            start = performance.now();
          let last = start;
          const svg = document.querySelector("#plot svg"),
            rect = svg.getBoundingClientRect(),
            base = scrollY;
          while (last - start < 10000) {
            const now = await new Promise((r) => requestAnimationFrame(r));
            if (now > last) f.push(now - last);
            last = now;
            const phase = (now - start) / 200;
            scrollTo(0, base + Math.sin(phase) * 60);
            svg.dispatchEvent(
              new PointerEvent("pointermove", {
                clientX: rect.left + rect.width * (0.5 + 0.4 * Math.sin(phase)),
              }),
            );
          }
          return f;
        });
        console.log(
          width,
          "frames",
          frames.length,
          frames.filter((x) => x <= 20).length / frames.length,
        );
      }
      const second = await ctx.newPage();
      await second.goto(url);
      await second.click("[data-view=report]");
      await second.waitForSelector(".paired");
      console.log(
        "switches",
        await p.evaluate(async () => {
          const select = document.querySelector("#pick");
          for (let i = 0; i < 100; i++) {
            select.value = (i % 30) + 1;
            select.dispatchEvent(new Event("change"));
            if (i % 10 === 0) await tick();
          }
          while (!document.querySelector("#plot svg")) await tick();
          return [
            select.value,
            document.querySelectorAll("#plot svg").length,
            document.querySelector("#trendTitle").textContent,
          ];
        }),
      );
    } else {
      console.log(
        await p.evaluate(() => [
          document.body.scrollWidth,
          document.querySelector(".entry").getBoundingClientRect().bottom,
        ]),
      );
      await p.screenshot({ path: ".dev/home5.png" });
      await p.focus("#plot svg");
      const prev = await p.innerText("#plot .readout");
      await p.keyboard.press("ArrowLeft");
      assert.notEqual(await p.innerText("#plot .readout"), prev);
      const clickDetail = async () => {
        await p.locator("[data-act=detail]").first().click();
        await p.waitForSelector("#prices svg");
      };
      await clickDetail();
      assert.equal(await p.locator("#prices svg").count(), 2);
      await p.click("[data-line='0']");
      await p.click("[data-zoom=in]");
      await p.click("[data-zoom=reset]");
      await p.locator("#prices svg").first().tap();
      await p.keyboard.press("Escape");
      assert.equal(
        await p.evaluate(() => document.activeElement.dataset.act),
        "detail",
      );
      await p.click("#hide");
      await clickDetail();
      assert.equal(await p.locator("#prices svg").count(), 1);
      assert(!/¥/.test(await p.innerText("#body")));
      await p.keyboard.press("Escape");
      await p.click("#hide");
      await p.setViewportSize({ width: 360, height: 800 });
      await p.tap("#filters");
      await p.fill("#search", "sample 02");
      await p.tap("#done");
      assert.equal(await p.locator(".entry").count(), 1);
      await clickDetail();
      assert(await p.evaluate(() => modal.scrollWidth <= modal.clientWidth));
      await p.keyboard.press("Escape");
      assert.equal(await p.inputValue("#search"), "sample 02");
      await p.tap("[data-view=report]");
      await p.waitForSelector("#calendar button");
      console.log((await p.innerText("#visuals")).slice(0, 270));
      await p.locator("#visuals").screenshot({ path: ".dev/charts5.png" });
      assert.equal(await p.evaluate(() => document.body.scrollWidth), 360);
      await p.locator("[data-compare]").first().tap();
      await p.waitForSelector("#body table");
      await p.keyboard.press("Escape");
      await p.locator(".dates .met").last().tap();
      await p.waitForSelector("#body table");
      await p.keyboard.press("Escape");
      const download = p.waitForEvent("download");
      await p.locator(".month").last().tap();
      await p.tap("#monthCsv");
      console.log((await download).suggestedFilename());
      await p.keyboard.press("Escape");
      await p.waitForSelector(".paired");
      await p.tap("[data-view=home]");
      await ctx.setOffline(true);
      await p.click("#refresh");
      await p.waitForSelector("#notice:has-text('连接中断')");
      assert.equal(await p.locator(".entry").count(), 1);
      await ctx.setOffline(false);
      await p.tap("#refresh");
      await p.waitForSelector("#notice", { state: "hidden" });
      console.log("UI ok");
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
