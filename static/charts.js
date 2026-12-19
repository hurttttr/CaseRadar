"use strict";
let historyJob, historyCache, pendingPlot;
const plotObserver = new IntersectionObserver((entries) => {
  if (entries.some((e) => e.isIntersecting) && pendingPlot) {
    const run = pendingPlot;
    pendingPlot = null;
    plotObserver.disconnect();
    run();
  }
});
function clearTrend() {
  historyJob?.abort();
  historyCache = null;
  pendingPlot = null;
  plotObserver.disconnect();
}
function historyFor(id, daily = false) {
  const path =
    "items/" +
    id +
    "/history?days=" +
    $("days").value +
    (daily ? "&daily=true" : "");
  if (historyCache?.path === path) return historyCache.request;
  historyJob?.abort();
  historyJob = new AbortController();
  const request = api(path, null, "GET", historyJob.signal).catch((e) => {
    if (historyCache?.request === request) historyCache = null;
    throw e;
  });
  historyCache = { path, request };
  return request;
}
function draw() {
  const g = ++version,
    box = $("plot"),
    i = item(chosen);
  box.redrawSeries = null;
  pendingPlot = null;
  plotObserver.disconnect();
  if (!i || $("grid").hidden) {
    clearTrend();
    if ($("trendHint")) $("trendHint").textContent = "";
    box.innerHTML =
      '<div class="empty">导入含费成本与 Steam 净到后查看折扣趋势</div>';
    return;
  }
  $("trendTitle").textContent =
    seriesType(i) === "intraday" ? "折扣趋势" : "每日趋势";
  if ($("trendHint")) $("trendHint").textContent = "";
  box.innerHTML = '<div class="empty">读取历史…</div>';
  pendingPlot = () => showSeries(box, i, false, g);
  plotObserver.observe(box);
}
function chartTable(headers, rows) {
  return (
    '<div class="scroll" tabindex="0"><table><thead><tr>' +
    headers.map((h) => '<th scope="col">' + h + "</th>").join("") +
    "</tr></thead><tbody>" +
    rows
      .map(
        (r) => "<tr>" + r.map((v) => "<td>" + v + "</td>").join("") + "</tr>",
      )
      .join("") +
    "</tbody></table></div>"
  );
}
async function showSeries(box, i, detail, g) {
  let h;
  const metric = seriesType(i);
  try {
    h = await historyFor(i.id, metric !== "intraday");
  } catch (e) {
    if (e.name !== "AbortError" && box.isConnected && g === version)
      box.textContent = "历史读取失败，请刷新重试";
    return;
  }
  if (!data || !box.isConnected || g !== version) return;
  if (h.daily) return dailyPlot(box, h, metric);
  if (!h.points.length && i.direct?.net && i.choices.length) {
    box.innerHTML =
      "<small>当前估算 · 暂无已核实的历史净额</small>" +
      i.choices
        .filter((c) => c.expires >= current())
        .map((c) =>
          row(
            esc(c.platform) + " · " + money(c.cost),
            "<b>" + c.ratio + " 折</b>",
          ),
        )
        .join("") +
      "<small>Steam 预计净到 " +
      money(i.direct.net) +
      " · 目标买入上限 " +
      money(i.ceiling) +
      "</small>";
    return;
  }
  if (!h.points.length) {
    box.innerHTML =
      '<div class="empty">区间内没有可净算的双侧报价<br>共 ' +
      h.samples +
      " 个报价时间点</div>";
    return;
  }
  const all = h.points,
    colors = ["blue", "warn", "c5Line", "good"],
    labels = ["BUFF 含费", "UU 含费", "C5 含费", "Steam 净到"],
    prices = (p) => [
      p.prices.BUFF?.cost,
      p.prices.UU?.cost,
      p.prices.C5?.cost,
      p.best.net,
    ],
    target = i.target / 1000;
  const toggle = [true, true, true, true];
  let count = all.length,
    selected = count - 1;
  const controls = detail
    ? "<h3>价格走势 · 近 " +
      $("days").value +
      ' 天</h3><div class="actions">' +
      (masked
        ? "金额已隐藏"
        : labels
            .map(
              (l, k) =>
                '<button class="' +
                colors[k] +
                '" data-line="' +
                k +
                '" aria-pressed="true">' +
                ["━ ", "┅ ", "··· ", "━ "][k] +
                l +
                "</button>",
            )
            .join("")) +
      '<button data-zoom="in">放大</button><button data-zoom="out">缩小</button><button data-zoom="reset">重置</button></div>'
    : "";
  if (!detail && $("trendHint")) {
    $("trendHint").textContent = h.estimated
      ? "自动采集 · 每时间段显示最后一次有效折扣"
      : "";
  }
  box.innerHTML =
    (detail && h.estimated
      ? "<small>自动采集 · 每个时间段显示最后一次有效折扣</small>"
      : "") +
    controls +
    '<div class="series"></div>';
  const host = box.querySelector(".series");
  function paint() {
    const start = Math.max(
      0,
      Math.min(all.length - count, selected - Math.floor(count / 2)),
    );
    const points = all.slice(start, start + count);
    const width = Math.max(260, box.clientWidth),
      first = count > 1 ? points[0].at : h.start,
      last = count > 1 ? points.at(-1).at : h.end;
    const X = (p) => 54 + ((width - 76) * (p.at - first)) / (last - first);
    const time = (t) =>
      local(t).slice(
        last - first < 86400 ? 11 : 5,
        last - first < 86400 ? 16 : 10,
      );
    const graphs = [];
    function graph(price) {
      const vals = price
        ? points.map(prices)
        : points.map((p) => [+p.best.ratio]);
      const values = vals.flatMap((row) =>
        row.filter((v, k) => v != null && (!price || toggle[k])),
      );
      if (!values.length) return "<p>当前图例没有有效价格</p>";
      if (!price) values.push(target);
      let low = Math.min(...values),
        high = Math.max(...values);
      const pad = Math.max(price ? 1 : 0.05, (high - low) * 0.14);
      low = Math.max(0, low - pad);
      high += pad;
      const Y = (v) => 12 + (101 * (high - v)) / (high - low);
      const title = price ? "含费价与净到（元）" : "预计折扣（折）";
      let svg =
        '<svg tabindex="0" role="img" aria-label="' +
        title +
        '，左右键查看各时间点" viewBox="0 0 ' +
        width +
        ' 150">';
      for (const v of [
        low,
        high,
        ...(!price && Y(target) - Y(high) > 15 && Y(low) - Y(target) > 15
          ? [target]
          : []),
      ]) {
        svg +=
          '<text x="0" y="' +
          (Y(v) + 4) +
          '">' +
          (price ? v / 100 : v).toFixed(2) +
          "</text>";
      }
      for (const v of [low, high, ...(price ? [] : [target])])
        svg +=
          '<path stroke="var(--' +
          (price || v !== target ? "line" : "good") +
          ')" stroke-dasharray="5 4" d="M52 ' +
          Y(v) +
          "H" +
          width +
          '"/>';
      for (let k = 0; k < vals[0].length; k++) {
        if (price && !toggle[k]) continue;
        const group = (j) =>
          price && k < 3
            ? points[j].prices[["BUFF", "UU", "C5"][k]]?.part
            : points[j].segment;
        let path = "",
          marks = "";
        points.forEach((p, j) => {
          const v = vals[j][k];
          if (v == null) return;
          const x = X(p).toFixed(1),
            y = Y(v).toFixed(1),
            join = j && group(j) === group(j - 1);
          path += (join ? "L" : "M") + x + " " + y;
          if (!join && (j === count - 1 || group(j) !== group(j + 1)))
            marks +=
              '<circle cx="' +
              x +
              '" cy="' +
              y +
              '" r="3" fill="currentColor"/>';
          if (!price && j && p.best.platform !== points[j - 1].best.platform)
            marks +=
              '<path fill="var(--warn)" d="M' +
              x +
              " " +
              y +
              'm0 -4l4 4 -4 4 -4 -4Z"/>';
        });
        svg +=
          '<g class="' +
          colors[k] +
          '"><path d="' +
          path +
          '" fill="none" stroke="currentColor" stroke-width="2" stroke-dasharray="' +
          ["none", "7 3", "2 2", "10 2"][k] +
          '"/>' +
          marks +
          "</g>";
      }
      graphs.push({ Y, vals });
      return (
        svg +
        '<text x="51" y="142">' +
        time(first) +
        '</text><text text-anchor="end" x="' +
        (width - 4) +
        '" y="142">' +
        time(last) +
        '</text><path class="cursor" stroke="var(--muted)" d="M0 4V119"/><circle r="4" fill="var(--card)" stroke="var(--blue)" stroke-width="2"/></svg>'
      );
    }
    const fields = (p) => [
      local(p.at),
      p.best.platform,
      ...(detail
        ? prices(p).map(money)
        : [money(p.best.cost), money(p.best.net)]),
      p.best.ratio + " 折",
    ];
    host.innerHTML =
      (detail && !masked
        ? "<small>含费与净到 · 元</small>" + graph(true)
        : "") +
      (detail ? "<small>预计折扣 · 折</small>" : "") +
      graph(false) +
      '<small class="readout" aria-live="polite"></small><details><summary>越低越省 · 目标 ' +
      target +
      ' 折 <span class="legend-dash" aria-hidden="true"></span> · ◆ 换平台 · 可净算 ' +
      h.valid +
      "/" +
      h.samples +
      " · 明细</summary></details>";
    const details = host.querySelector("details");
    details.ontoggle = () => {
      if (details.open && !details.querySelector("table"))
        details.insertAdjacentHTML(
          "beforeend",
          chartTable(
            ["时间", "最优", ...(detail ? labels : ["含费", "净到"]), "折扣"],
            points.map(fields),
          ),
        );
    };
    const svgs = host.querySelectorAll("svg");
    function focus(j) {
      j = Math.max(0, Math.min(j, count - 1));
      selected = start + j;
      const p = points[j],
        x = X(p);
      svgs.forEach((svg, k) => {
        const { Y, vals } = graphs[k],
          cursor = svg.querySelector(".cursor"),
          dot = cursor.nextElementSibling;
        cursor.setAttribute("transform", "translate(" + x + " 0)");
        const value = vals[j].find(
          (v, n) => v != null && (k === graphs.length - 1 || toggle[n]),
        );
        dot.setAttribute("cx", x);
        dot.setAttribute("cy", value == null ? -20 : Y(value));
      });
      host.querySelector(".readout").textContent = detail
        ? [
            local(p.at),
            ...prices(p).map((v, n) => labels[n] + " " + money(v)),
            ...(p.bid ? ["Steam 求购 " + money(p.bid)] : []),
            p.best.platform + " 最优 " + p.best.ratio + " 折",
          ].join(" · ")
        : fields(p).join(" · ");
    }
    svgs.forEach((svg) => {
      svg.onkeydown = (e) => {
        if (["ArrowLeft", "ArrowRight"].includes(e.key)) {
          e.preventDefault();
          focus(selected - start + (e.key === "ArrowLeft" ? -1 : 1));
        }
      };
      svg.onpointerdown = svg.onpointermove = (e) => {
        const matrix = svg.getScreenCTM();
        if (!matrix) return;
        const px = (e.clientX - matrix.e) / matrix.a;
        const j = points.reduce(
          (a, p, b) =>
            Math.abs(X(p) - px) < Math.abs(X(points[a]) - px) ? b : a,
          0,
        );
        if (selected !== start + j) focus(j);
      };
    });
    focus(selected - start);
  }
  box.onclick = (e) => {
    const { line, zoom } = e.target.dataset;
    if (line != null) {
      toggle[line] = !toggle[line];
      e.target.setAttribute("aria-pressed", toggle[line]);
    } else if (zoom === "reset") {
      count = all.length;
      selected = count - 1;
      toggle.fill(true);
      box
        .querySelectorAll("[data-line]")
        .forEach((b) => b.setAttribute("aria-pressed", "true"));
    } else if (zoom)
      count = Math.min(
        all.length,
        Math.max(2, Math.ceil(count * (zoom === "in" ? 0.5 : 2))),
      );
    else return;
    paint();
  };
  box.redrawSeries = paint;
  paint();
}
let layoutTimer;
window.addEventListener("resize", () => {
  clearTimeout(layoutTimer);
  layoutTimer = setTimeout(() => {
    for (const id of ["prices", "plot"]) {
      const box = $(id);
      if (box?.clientWidth && box.querySelector(".series"))
        box.redrawSeries?.();
    }
  }, 150);
});
function analysisCharts(r, f) {
  const host = $("visuals"),
    base = f.platform || "UU",
    other = base === "UU" ? "BUFF" : "UU";
  const share = (p, w, n) => percentage(p === base ? w : n - w, n);
  const missing = ["BUFF", "UU"].filter(
    (p) => !r.months.some((m) => m.platform === p && m.stats.days),
  );
  const compare = r.common
    ? [base, other]
        .map(
          (p, k) =>
            '<button class="compareBar" data-compare="' +
            p +
            '">' +
            p +
            '<svg viewBox="0 0 100 8" preserveAspectRatio="none" aria-hidden="true"><rect width="' +
            (100 * (k ? r.common - r.wins : r.wins)) / r.common +
            '" height="8" fill="var(--' +
            (k ? "good" : "blue") +
            ')"/></svg>' +
            share(p, r.wins, r.common) +
            "</button>",
        )
        .join("")
    : "<p>暂无共同样本 · " +
      (f.platform
        ? "缺少 " + base + " 与 " + other + " 同轮有效报价"
        : missing.length
          ? "缺少 " + missing.join("、") + " 有效报价"
          : "BUFF 与 UU 有效轮次未重合") +
      "</p>";
  const days = new Map();
  for (const d of r.days)
    if (d.samples) {
      if (!days.has(d.day)) days.set(d.day, []);
      days.get(d.day).push(d);
    }
  const months = new Map();
  const from = Date.parse(r.from),
    to = Date.parse(r.to);
  if (to - from < 366 * 86400000)
    for (let t = from; t <= to; t += 86400000) {
      const date = new Date(t).toISOString().slice(0, 10),
        m = date.slice(0, 7);
      if (!months.has(m)) months.set(m, []);
      months.get(m).push(date);
    }
  const state = (d) =>
    !days.has(d)
      ? ["unknown", "–", "缺测"]
      : days.get(d).some((x) => x.seven)
        ? ["met", "✓", "达标"]
        : ["over", "×", "未达标"];
  const closed = r.ledger.months.filter((m) => m.closed).reverse();
  const max = Math.max(1, ...closed.flatMap((m) => [m.cost, m.net])),
    top = Math.max(7, ...closed.map((m) => +m.ratio)) * 1.1;
  const gap = (a, b) =>
    Date.parse(b.month + "-01") - Date.parse(a.month + "-01") > 32 * 86400000;
  const y = (m) => 60 - (58 * m.ratio) / top;
  const bars = closed
    .map((m, j) => {
      const a = closed[j - 1],
        b = closed[j + 1];
      const path =
        (a && !gap(a, m) ? "M0 " + (y(a) + y(m)) / 2 + "L50 " + y(m) : "") +
        (b && !gap(m, b) ? "M50 " + y(m) + "L100 " + (y(m) + y(b)) / 2 : "");
      return (
        '<button class="month" data-month="' +
        m.month +
        '">' +
        (masked
          ? ""
          : '<svg viewBox="0 0 100 108" aria-hidden="true">' +
            [m.cost, m.net]
              .map(
                (n, k) =>
                  '<rect x="' +
                  (k ? 52 : 22) +
                  '" width="26" height="' +
                  (100 * n) / max +
                  '" y="' +
                  (104 - (100 * n) / max) +
                  '" fill="var(--' +
                  (k ? "good" : "blue") +
                  ')"/>',
              )
              .join("") +
            "</svg><small>" +
            money(m.cost) +
            "<br>" +
            money(m.net) +
            "</small>") +
        '<svg viewBox="0 0 100 64" aria-hidden="true"><path d="' +
        path +
        '" stroke="var(--warn)" stroke-width="2"/><circle cx="50" cy="' +
        y(m) +
        '" r="4" fill="var(--warn)"/></svg>' +
        m.ratio +
        " 折<small>" +
        m.month +
        "</small></button>"
      );
    })
    .join("");
  host.innerHTML =
    '<div class="split"><section><h3>同轮最低价占比</h3><small>共同样本 ' +
    r.common +
    " 轮 · 并列各计一半 · 点平台查看商品</small>" +
    compare +
    "<h3>实际结清 · " +
    r.ledger.n +
    " 批</h3><small>" +
    (masked
      ? "金额已隐藏"
      : '<span class="blue">■ 成本</span>　<span class="good">■ 净到</span> · 从零起算') +
    '　<span class="warn">● 综合折扣</span> · 点月份查看批次</small><div class="monthly">' +
    (bars || "<p>本期暂无结清记录</p>") +
    "</div>" +
    (closed.length
      ? "<details><summary>结清月度数据表</summary>" +
        chartTable(
          ["月份", "批数", "成本", "净到", "折数"],
          closed.map((m) => [
            m.month,
            m.closed,
            money(m.cost),
            money(m.net),
            m.ratio,
          ]),
        ) +
        "</details>"
      : "") +
    '</section><section><h3>七折达标日历</h3><small>✓ 达标　× 未达标　– 缺测不计失败</small><div id="calendar"></div></section></div>';
  const keys = [...months.keys()];
  function calendar(index) {
    const m = keys[index];
    if (!m) {
      $("calendar").textContent = "请选择一年以内的区间查看每日观测";
      return;
    }
    const dates = months.get(m);
    $("calendar").innerHTML =
      '<div class="row"><button aria-label="上月" data-step="-1" ' +
      (index ? "" : "disabled") +
      ">‹</button><b>" +
      m +
      '</b><button aria-label="下月" data-step="1" ' +
      (index === keys.length - 1 ? "disabled" : "") +
      '>›</button></div><div class="dates">' +
      [..."一二三四五六日"].map((d) => "<small>" + d + "</small>").join("") +
      "<span></span>".repeat((new Date(dates[0]).getUTCDay() + 6) % 7) +
      dates
        .map((d) => {
          const [cls, symbol, label] = state(d);
          return (
            '<button class="' +
            cls +
            '" aria-label="' +
            d +
            " " +
            label +
            '" data-date="' +
            d +
            '">' +
            Number(d.slice(-2)) +
            "<small>" +
            symbol +
            "</small></button>"
          );
        })
        .join("") +
      "</div>";
    $("calendar")
      .querySelectorAll("[data-step]")
      .forEach(
        (b) =>
          (b.onclick = () => {
            calendar(index + Number(b.dataset.step));
            $("calendar")
              .querySelector(
                '[data-step="' + b.dataset.step + '"]:not(:disabled)',
              )
              ?.focus();
          }),
      );
  }
  calendar(keys.length - 1);
  host.onclick = (e) => {
    const button = e.target.closest("button");
    if (!button) return;
    const { compare: p, month: m, date: d } = button.dataset;
    if (p) {
      const groups = new Map();
      for (const row of r.months.filter(
        (x) => x.platform === base && x.stats.common,
      )) {
        const s = groups.get(row.item) || { wins: 0, n: 0 };
        s.n += row.stats.common;
        s.wins += row.stats.wins;
        groups.set(row.item, s);
      }
      show(
        p + " · 同轮最低价占比",
        chartTable(
          ["商品", "共同样本", "占比"],
          [...groups].map(([id, s]) => [name(id), s.n, share(p, s.wins, s.n)]),
        ),
      );
    }
    if (d) {
      const rows = (days.get(d) || []).sort(
        (a, b) => a.ratio.min - b.ratio.min,
      );
      show(
        d + " · " + state(d)[2],
        rows.length
          ? "<p>按商品与平台分别统计，当日最佳在首行。</p>" +
              chartTable(
                [
                  "商品",
                  "平台",
                  "最佳折数",
                  "最佳时间",
                  "含费",
                  "净到",
                  "达标 / 有效轮数",
                ],
                rows.map((x) => [
                  name(x.item),
                  x.platform,
                  x.ratio.min.toFixed(2),
                  x.best ? local(x.best.at).slice(11) : "未记录",
                  money(x.best?.cost),
                  money(x.best?.net),
                  (x.hits ?? "未记录") + " / " + x.samples,
                ]),
              )
          : "无有效观测，未计入失败。",
      );
    }
    if (m) {
      const lots = data.lots.filter(
        (l) =>
          l.closed &&
          local(l.closed).startsWith(m) &&
          local(l.closed).slice(0, 10) >= r.from &&
          local(l.closed).slice(0, 10) <= r.to &&
          (!f.item || l.item == f.item) &&
          (!f.category || item(l.item).category === f.category) &&
          (!f.platform || l.platform === f.platform),
      );
      const stats = closed.find((x) => x.month === m);
      if (
        lots.length !== stats.closed ||
        total(lots, "cost") !== stats.cost ||
        total(lots, "net") !== stats.net
      )
        return message("账本已更新，请刷新后再查看");
      show(
        m + " · 已结清 " + lots.length + " 批",
        chartTable(
          ["批次", "商品", "平台", "数量", "成本", "净到", "结清"],
          lots.map((l) => [
            l.id,
            name(l.item),
            l.platform,
            l.qty,
            money(l.cost),
            money(l.net),
            local(l.closed),
          ]),
        ),
        { size: "lg" },
      );
    }
  };
}

function seriesType(i) {
  const selected = $("seriesMode").value;
  return selected === "auto"
    ? i.mode === "daily"
      ? "median"
      : "intraday"
    : selected;
}

function dailyPlot(box, h, metric) {
  const label = {
    median: "Steam 成交中位价（美元）",
    sold: "滚动 24 小时成交量（件）",
    ratio: "每日最后一次有效折扣（折）",
  }[metric];
  const date = (d) => new Date(d * 86400000).toISOString().slice(0, 10);
  const pts = h.points
    .map((p) => ({
      day: p.day,
      at: metric === "ratio" ? p.best?.at : p.at,
      value: metric === "ratio" ? p.best?.ratio : p[metric],
    }))
    .filter((p) => p.value != null);
  const head =
    "<small>" +
    label +
    " · 有效 " +
    pts.length +
    " / " +
    (h.end - h.start + 1) +
    " 天</small>";
  if (!pts.length || (masked && metric === "median")) {
    box.innerHTML =
      head +
      '<div class="empty">' +
      (!pts.length ? "暂无有效记录，缺失日期不补零" : "金额已隐藏") +
      "</div>";
    return;
  }
  const fmt = (v) =>
    metric === "median"
      ? "$" + (v / 100).toFixed(2)
      : metric === "sold"
        ? Math.round(v).toLocaleString("zh-CN")
        : (+v).toFixed(2);
  const width = Math.max(280, box.clientWidth);
  const values = pts.map((p) => +p.value);
  const low = Math.min(...values),
    high = Math.max(...values);
  const x = (d) => 70 + ((width - 86) * (d - h.start)) / (h.end - h.start);
  const y = (v) => (high === low ? 65 : 112 - (94 * (v - low)) / (high - low));
  let path = "",
    marks = "";
  pts.forEach((p, j) => {
    const join = pts[j - 1]?.day === p.day - 1;
    path += (join ? "L" : "M") + x(p.day) + " " + y(p.value);
    marks +=
      '<circle cx="' +
      x(p.day) +
      '" cy="' +
      y(p.value) +
      '" r="' +
      (join ? 2 : 3) +
      '" fill="var(--blue)"><title>' +
      local(p.at) +
      " · " +
      fmt(p.value) +
      "</title></circle>";
  });
  box.innerHTML =
    head +
    '<div class="series"><svg role="img" aria-label="' +
    label +
    '" viewBox="0 0 ' +
    width +
    ' 148">' +
    '<text x="0" y="22">' +
    fmt(high) +
    "</text>" +
    (high === low ? "" : '<text x="0" y="116">' + fmt(low) + "</text>") +
    '<path d="' +
    path +
    '" stroke="var(--blue)" fill="none" stroke-width="2"/>' +
    marks +
    '<text x="4" y="140">' +
    date(h.start) +
    '</text><text text-anchor="end" x="' +
    (width - 4) +
    '" y="140">' +
    date(h.end) +
    "</text></svg></div>" +
    "<details><summary>最近 " +
    local(pts.at(-1).at) +
    " · " +
    fmt(pts.at(-1).value) +
    "　查看明细</summary>" +
    chartTable(
      ["北京时间", label],
      pts
        .slice()
        .reverse()
        .map((p) => [local(p.at), fmt(p.value)]),
    ) +
    "</details>";
}
