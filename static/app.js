"use strict";
const $ = (id) => document.getElementById(id),
  esc = (x) =>
    String(x ?? "").replace(/[&<>"']/g, (c) => "&#" + c.charCodeAt(0) + ";");
let data,
  view = "home",
  chosen,
  page = 0,
  version = 0,
  toast,
  masked = localStorage.mask === "1",
  started;
const categories = {
  case: "武器箱",
  capsule: "胶囊",
  package: "礼包",
  terminal: "密封终端",
  skin: "枪皮",
};
const frequencies = {
  daily: "每日采样",
  auto: "按周自动调整",
  fast: "高频采集",
  local: "仅本地",
};
function modeField(current) {
  return (
    '<label>采集方式<select name="mode">' +
    Object.entries(frequencies)
      .map(
        ([key, label]) =>
          '<option value="' +
          key +
          '"' +
          (current === key ? " selected" : "") +
          ">" +
          label +
          "</option>",
      )
      .join("") +
    "</select></label>"
  );
}
const titles = {
  home: "折扣总览",
  market: "行情与核价",
  stock: "库存与记账",
  report: "账本概览",
  more: "观察池与设置",
};
const local = (t) =>
  t
    ? new Date((t + 28800) * 1000).toISOString().slice(0, 16).replace("T", " ")
    : "未知";
const dt = (t) => local(t).replace(" ", "T"),
  seconds = (t) => (t ? Date.parse(t + ":00+08:00") / 1000 : null);
const money = (v) =>
  v == null ? "—" : masked ? "••••" : "¥" + (v / 100).toFixed(2);
const current = () => data.now + Math.floor((Date.now() - started) / 1000);
const item = (id) => data.items.find((i) => i.id == id),
  name = (id) => esc(item(id)?.name);
const total = (rows, key) => rows.reduce((sum, r) => sum + r[key], 0);
const ratio = (lots) =>
  total(lots, "net")
    ? ((10 * total(lots, "cost")) / total(lots, "net")).toFixed(2) + " 折"
    : "—";
const btn = (text, act, id = "", cls = "") =>
  '<button class="' +
  cls +
  '" data-act="' +
  act +
  '" data-id="' +
  id +
  '">' +
  text +
  "</button>";
const link = (text, url) =>
  '<a target="_blank" rel="noopener noreferrer" href="' +
  esc(url) +
  '">' +
  text +
  " ↗</a>";
const row = (a, b) =>
  '<div class="row line"><div>' + a + "</div>" + b + "</div>";
function message(s) {
  if ($("modal").open) {
    $("error").textContent = s;
    return;
  }
  clearTimeout(toast);
  $("message").textContent = s;
  $("message").hidden = false;
  toast = setTimeout(() => ($("message").hidden = true), 4500);
}
function show(title, html) {
  $("modal").scrollTop = 0;
  $("caption").textContent = title;
  $("body").innerHTML = html;
  $("error").textContent = "";
  if (!$("modal").open) $("modal").showModal();
}
function loggedOut() {
  steamStock = null;

  clearTrend();
  generation++;
  $("drawer").close();
  $("body").replaceChildren();
  version++;
  data = null;
  $("dealNotice").replaceChildren();
  $("modal").close();
  $("app").hidden = true;
  $("welcome").hidden = true;
  $("welcomeForm").replaceChildren();
  $("login").hidden = false;
  $("password").focus();
}
async function api(path, body, method = body == null ? "GET" : "POST", signal) {
  const csv = body instanceof File;
  const res = await fetch("/api/" + path, {
    method,
    signal,
    headers: {
      "Content-Type": csv ? "text/csv" : "application/json",
      "X-CSRF-Token": data?.csrf || "",
      ...(path === "setup" ? { "X-Radar-Setup": "1" } : {}),
    },
    body: body == null ? undefined : csv ? body : JSON.stringify(body),
  });
  if (res.status === 401) {
    loggedOut();
    if (path === "dashboard") return null;
  }
  if (!res.ok) throw Error((await res.text()) || "请求失败 " + res.status);
  return res.json();
}
let generation = 0;
async function refresh() {
  const g = ++generation;
  try {
    const snapshot = await api("dashboard");
    if (!snapshot || g !== generation) return;
    clearTrend();
    offline = false;
    data = snapshot;
    started = Date.now();
    $("notice").hidden = true;
    $("login").hidden = true;
    if (snapshot.onboarding) {
      const settings = await api("preferences");
      if (g === generation) welcome(snapshot.onboarding, settings);
      return;
    }
    $("welcome").hidden = true;
    $("welcomeForm").replaceChildren();
    $("app").hidden = false;
    if (!item(chosen)) chosen = ranked()[0]?.i.id ?? data.items[0]?.id;
    render();
  } catch (e) {
    if (g !== generation) return;
    $("notice").hidden = false;
    unavailable();
    if (!data) loggedOut();
    message(e.message);
  }
}
function theme() {
  const mode = localStorage.theme || "auto";
  document.documentElement.classList.toggle(
    "dark",
    mode === "dark" ||
      (mode === "auto" && matchMedia("(prefers-color-scheme:dark)").matches),
  );
  $("theme").textContent = { auto: "系统主题", dark: "深色", light: "浅色" }[
    mode
  ];
}
theme();
matchMedia("(prefers-color-scheme:dark)").addEventListener("change", theme);
$("theme").onclick = () => {
  localStorage.theme = { auto: "light", light: "dark", dark: "auto" }[
    localStorage.theme || "auto"
  ];
  theme();
};
$("hide").onclick = () => {
  masked = !masked;
  localStorage.mask = +masked;
  render();
};
$("login").onsubmit = async (e) => {
  e.preventDefault();
  try {
    await api("login", { password: $("password").value });
    $("password").value = "";
    await refresh();
    if (!data) message("未能建立会话，请检查浏览器 Cookie 和 HTTP 访问设置");
  } catch (e) {
    message(e.message);
  }
};
$("refresh").onclick = refresh;
$("close").onclick = () => $("modal").close();
$("filters").onclick = () => {
  $("drawer").prepend($("filterbar"));
  $("drawer").showModal();
};
$("done").onclick = () => $("drawer").close();
$("drawer").onclose = () => $("filters").after($("filterbar"));
let offline = false;
function unavailable() {
  offline = true;
  if ($("monitorLabel")) $("monitorLabel").textContent = "监控状态未知";
  $("notice").hidden = false;
  $("notice").textContent = data
    ? "连接中断，保留上次快照，监控状态未知。"
    : "连接中断，请重试。";
  $("stamp").textContent = data ? "离线快照 · " + local(data.now) : "";
}
window.addEventListener("offline", unavailable);
window.addEventListener("online", () => {
  if (data) $("notice").textContent = "网络已恢复，点击刷新确认最新状态。";
});

function go(v) {
  view = v;
  render();
  window.scrollTo(0, 0);
}
function ranked(platform = "") {
  return data.items
    .filter((i) => i.enabled)
    .map((i) => ({
      i,
      b: i.choices.find(
        (c) => c.expires >= current() && (!platform || c.platform === platform),
      ),
    }))
    .sort((x, y) =>
      !x.b ? +!!y.b : !y.b ? -1 : x.b.cost * y.b.net - y.b.cost * x.b.net,
    );
}
function due(l) {
  return l.available && l.available <= current() ? l.left - l.held : 0;
}
function summary() {
  const active = ranked(),
    best = active[0],
    closed = data.lots.filter(
      (l) =>
        l.closed &&
        local(l.closed).slice(0, 7) === local(current()).slice(0, 7),
    );
  const expired = active.filter(
    ({ i, b }) =>
      !b &&
      (i.reason?.includes("过期") ||
        i.choices.length ||
        (!i.quotes.length && problems(observations(i)).includes("过期"))),
  ).length;
  const ready = data.lots.filter(due);
  const metric = (act, title, value, sub) =>
    btn(
      title + "<strong>" + value + "</strong><small>" + sub + "</small>",
      act,
    );
  $("metrics").innerHTML =
    metric(
      "hits",
      "当前达标",
      active.filter((x) => x.b?.hit).length + " / " + active.length,
      expired + " 件报价过期",
    ) +
    metric(
      "best",
      "最低预计折扣",
      best?.b ? best.b.ratio + " 折" : "—",
      best?.b ? name(best.i.id) : "暂无可算报价",
    ) +
    metric(
      "stock",
      "已到可售时间",
      ready.reduce((n, l) => n + due(l), 0) + " 件",
      ready.length + " 批待核对",
    ) +
    metric(
      "report",
      "本月实际折扣",
      ratio(closed),
      closed.length ? "已结清 " + closed.length + " 批" : "暂无结清记录",
    );
  $("tasks").innerHTML =
    "<h2>今天待处理</h2>" +
    row("可核对上架 · " + ready.length + " 批", btn("查看库存", "stock")) +
    row(
      "待核费 · " +
        active.filter((x) => x.i.reason?.includes("核费")).length +
        " 件",
      btn("补录净额", "fee"),
    ) +
    row(
      '<span id="monitorLabel">' + sourceLabel() + "</span>",
      btn("查看行情源", "source"),
    ) +
    "<small>单件估算，数量待核。所有交易由本人确认。</small>";
}

function dealLine(a) {
  const b = a.snapshot.best;
  const label = esc(b.platform) + " · " + esc(b.ratio) + " 折";
  const expired = b.expires < current();
  return row(
    "<b>" +
      esc(a.name) +
      "</b> · " +
      label +
      "<small>" +
      local(a.at) +
      " · 买入 " +
      money(b.cost) +
      " · 估计净到 " +
      money(b.net) +
      (expired ? " · 报价已过期" : "") +
      "</small>",
    b.url ? link("去 " + esc(b.platform) + " 核价", b.url) : "",
  );
}
let lastDeal = 0;
function showDeals(src) {
  const deals = src.alerts.filter((a) => a.snapshot.source === "steam-direct");
  const box = $("dealNotice");
  box.hidden = !deals.length;
  if (!deals.length) return;
  const latest = deals[0];
  const newDeal = lastDeal !== latest.id;
  if (
    newDeal &&
    latest.snapshot.best.expires >= current() &&
    current() - latest.at < 120
  ) {
    message(
      "低于七折 · " +
        latest.name +
        " · " +
        latest.snapshot.best.platform +
        " " +
        latest.snapshot.best.ratio +
        " 折",
    );
  }
  lastDeal = latest.id;
  const open = box.querySelector("details")?.open;
  box.innerHTML =
    '<b class="good">低于七折 · 站内提醒</b>' +
    dealLine(latest) +
    (deals.length > 1
      ? "<details" +
        (open ? " open" : "") +
        "><summary>查看前 " +
        (deals.length - 1) +
        " 条提醒</summary>" +
        deals.slice(1).map(dealLine).join("") +
        "</details>"
      : "");
}
function render() {
  $("heading").textContent = titles[view];
  $("hide").textContent = masked ? "显示金额" : "隐藏金额";
  $("stamp").textContent =
    sourceLabel() + " · 快照 " + local(data.now) + " · 上海时间";
  const src = data.source;
  showDeals(src);
  if (src.configured && (src.paused || src.failures >= 3)) {
    $("notice").hidden = false;
    $("notice").textContent =
      src.paused ||
      "连续 " +
        src.failures +
        " 轮采集失败。请检查行情源，最近成功 " +
        local(src.last);
  }
  if (src.alerts.length)
    $("stamp").textContent += " · 站内提醒 " + src.alerts.length + " 条";
  document
    .querySelectorAll("nav button")
    .forEach((b) => b.classList.toggle("active", b.dataset.view === view));
  for (const id of ["stock", "report", "more"]) $(id).hidden = view !== id;
  $("metrics").hidden = $("tasks").hidden = view !== "home";
  $("grid").hidden = !["home", "market"].includes(view);
  summary();
  quotes();
  if (view === "stock") stock();
  else $("stock").replaceChildren();
  if (view !== "report") $("report").replaceChildren();
  report();
  if (view === "more") more();
  else $("more").replaceChildren();
  if (offline) unavailable();
  $("pick").innerHTML = data.items
    .map((i) => '<option value="' + i.id + '">' + name(i.id) + "</option>")
    .join("");
  $("pick").value = chosen || "";
  $("pick").hidden = !chosen;
  draw();
}

let steamStock = null;
function quotes() {
  const fx = data.market?.fx;
  const active = data.items.filter(
    (i) => i.enabled && data.source.active.includes(i.name),
  );
  const count = active.filter((i) => i.direct?.cny).length;
  $("steamProgress").textContent =
    "Steam 自动查询 · 高频约 5 分钟，低频每日 · 有效求购 " +
    count +
    " / " +
    active.length +
    (fx?.micros && current() - fx.at < 900
      ? " · 1 美元 ≈ " +
        (fx.micros / 1000000).toFixed(4) +
        " 元（" +
        fx.source +
        " " +
        (fx.date || local(fx.at).slice(11)) +
        "）"
      : " · 暂无可用汇率") +
    (data.market?.message ? " · " + data.market.message : "");

  const platform = $("platform").value,
    category = $("category").value,
    q = $("search").value.trim().toLowerCase();
  const rows = ranked(platform).filter(
    ({ i, b }) =>
      (!category || i.category === category) &&
      i.name.toLowerCase().includes(q) &&
      (!$("hit").checked || b?.hit) &&
      (!platform ||
        [...i.quotes, ...observations(i)].some((x) => x.platform === platform)),
  );
  if ($("ranking").value === "volume")
    rows.sort((a, b) => (b.i.volume ?? -1) - (a.i.volume ?? -1));
  page = Math.min(page, Math.max(0, Math.ceil(rows.length / 50) - 1));
  $("quotes").innerHTML =
    rows
      .slice(page * 50, page * 50 + 50)
      .map(({ i, b }) => {
        const s = i.quotes.find((x) => x.platform === "STEAM");
        const obs = observations(i);
        const price = (p) => {
          const quote = i.quotes.find((x) => x.platform === p);
          const raw = obs.find((x) => x.platform === p);
          const choice = i.choices.find(
            (x) => x.platform === p && x.expires >= current(),
          );
          const at = quote?.at ?? raw?.at;
          const ask =
            quote?.ask ?? (raw?.ask ? Math.round(Number(raw.ask) * 100) : null);
          const best = b?.platform === p;
          return (
            '<div class="' +
            (best ? "good" : "") +
            '"><small>' +
            (i.links?.[p] ? link(p, i.links[p]) : p) +
            (best ? " · 最低" : "") +
            "</small>" +
            money(
              choice?.cost ?? (ask == null ? null : ask + (quote?.fee ?? 0)),
            ) +
            "<small>" +
            (choice
              ? (choice.hit ? "✓ " : "") + choice.ratio + " 折"
              : !ask
                ? "暂无报价"
                : !at || current() - at > 1800
                  ? "已过期"
                  : d && Math.abs(d.at - at) > 900
                    ? "不同步 · " + ageLabel({ at })
                    : quote && quote.fee == null
                      ? "买费未设置"
                      : ageLabel({ at })) +
            "</small></div>"
          );
        };
        const d = i.direct;
        const bid = d ? d.cny : s?.bid;
        const net = d ? d.net : (i.net ?? s?.net);
        return (
          '<div class="entry"><b>' +
          name(i.id) +
          "<small>" +
          categories[i.category] +
          " · 目标 " +
          (i.target / 1000).toFixed(2) +
          ' 折</small><small title="' +
          esc(local(i.volumeAt)) +
          '">Steam 24h 成交 ' +
          (i.volume == null ? "—" : i.volume.toLocaleString("zh-CN") + " 件") +
          "</small></b>" +
          price("BUFF") +
          price("UU") +
          price("C5") +
          "<div><small>Steam 求购 / 净到</small>" +
          (d && d.bid == null ? "暂无买单" : money(bid) + " / " + money(net)) +
          "<small>" +
          (d
            ? (d.currency === "CNY"
                ? "人民币直查"
                : d.cny
                  ? "折算估值"
                  : "无法折算") +
              " · " +
              local(d.at).slice(11)
            : s
              ? esc(i.source)
              : "等待自动更新") +
          "</small></div>" +
          btn("核价", "detail", i.id) +
          "</div>"
        );
      })
      .join("") ||
    '<div class="empty">' +
      (data.items.length ? "暂无符合条件的商品" : "请先导入 CSV 开始观察") +
      "</div>";
  $("pages").innerHTML =
    rows.length > 50
      ? (page ? btn("上一页", "prev") : "") +
        "第 " +
        (page + 1) +
        " 页" +
        ((page + 1) * 50 < rows.length ? btn("下一页", "next") : "")
      : "";
}
for (const k of ["search", "hit", "category", "platform", "ranking"])
  $(k).oninput = () => {
    page = 0;
    quotes();
  };
$("pick").onchange = () => {
  chosen = +$("pick").value;
  draw();
};
$("days").onchange = draw;
$("seriesMode").onchange = draw;
const states = {
  listed: "已挂售",
  cancelled: "已撤单",
  pending: "成交待到账",
  paid: "已到账",
};
function steam(n) {
  const url = new URL("https://steamcommunity.com/market/multisell");
  url.searchParams.set("appid", "730");
  url.searchParams.set("contextid", "2");
  url.searchParams.append("items[]", n);
  return url.href.replaceAll("+", "%20");
}

async function syncInventory() {
  const id = data.steamId,
    session = data.csrf;
  steamStock = null;
  if (view === "stock") stock();
  const status = $("steamStatus");
  if (status) status.textContent = "正在读取 CS2 库存…";
  try {
    const result = await api("steam/inventory", {});
    if (data?.csrf !== session || result.id !== id || data.steamId !== id)
      return;
    steamStock = result;
    if (view === "stock") stock();
  } catch (e) {
    if (status) status.textContent = e.message;
    throw e;
  }
}
function steamPanel() {
  const id = data.steamId;
  const start = '<section class="card"><div class="row"><h2>Steam 库存</h2>';
  if (!id)
    return (
      start +
      btn("登录 Steam", "steamLogin", "", "primary") +
      "</div><p>在 Steam 官网登录后读取公开的 CS2 库存。只在本次面板会话中关联，不会改动账本。</p></section>"
    );
  let html =
    start +
    '<div class="actions">' +
    btn("刷新库存", "steamSync") +
    btn("解除关联", "steamUnlink") +
    "</div></div><small>Steam ID " +
    esc(id) +
    " · " +
    link("库存隐私设置", "https://steamcommunity.com/my/edit/settings") +
    '</small><p id="steamStatus">仅同步公开库存。上架时需在 Steam 确认价格和数量。</p>';
  if (steamStock?.id === id) {
    const rows = steamStock.items;
    html +=
      "<b>共 " +
      total(rows, "qty") +
      " 件 · 可上架 " +
      total(rows, "sellable") +
      " 件</b><small>同步于 " +
      local(steamStock.at) +
      "</small>";
    const inventory =
      "https://steamcommunity.com/profiles/" + id + "/inventory/#730";
    for (const x of rows)
      html += row(
        esc(x.name) +
          "<small>持有 " +
          x.qty +
          " 件 · 可上架 " +
          x.sellable +
          " 件</small>",
        x.sellable
          ? link(
              x.commodity ? "去上架" : "去库存选择",
              x.commodity
                ? steam(x.name)
                : inventory +
                    (x.asset ? "_2_" + encodeURIComponent(x.asset) : ""),
            )
          : "暂不可售",
      );
  }
  return html + "</section>";
}
function stock() {
  let html =
    '<div class="row"><p>实际可售数量以 Steam 库存为准。打开页面不会更改账本。</p>' +
    btn("登记买入", "buy", "", "primary") +
    "</div>";
  for (const i of data.items) {
    const lots = data.lots.filter((l) => l.item === i.id && l.left);
    if (!lots.length) continue;
    const ready = lots.reduce((n, l) => n + due(l), 0),
      unknown = total(
        lots.filter((l) => !l.available),
        "left",
      );
    html +=
      '<article class="card"><h2>' +
      name(i.id) +
      "</h2><p>可核对 " +
      ready +
      " 件 · 保护期 " +
      total(
        lots.filter((l) => l.available > current()),
        "left",
      ) +
      " 件 · 时间未知 " +
      unknown +
      " 件 · 已挂售 " +
      total(lots, "held") +
      ' 件</p><div class="actions">' +
      (ready
        ? link("去 Steam 批量上架", steam(i.name))
        : "<button disabled>去 Steam 批量上架</button>") +
      btn("复制名称", "copy", i.id) +
      link("Steam 库存", "https://steamcommunity.com/my/inventory/") +
      "</div></article>";
  }
  html += '<div class="card"><h2>手工账本 · ' + data.lots.length + " 批</h2>";
  for (const l of data.lots) {
    html += row(
      "<b>#" +
        l.id +
        " " +
        name(l.item) +
        "</b> · " +
        l.platform +
        (l.signal ? " · 关联信号 #" + l.signal : "") +
        "<p>收货 " +
        local(l.received) +
        " · 可售 " +
        local(l.available) +
        "</p>买入 " +
        l.qty +
        " 件 / " +
        money(l.cost) +
        " · 未售 " +
        l.left +
        " 件 / " +
        money(l.remaining) +
        "<p>已到账 " +
        money(l.net) +
        " · 待到账 " +
        money(l.pending) +
        (l.closed ? " · 结清 " + ratio([l]) : "") +
        "</p>",
      l.left > l.held ? btn("登记销售", "sale", l.id) : "",
    );
    html +=
      '<div class="row">' +
      btn("更正总成本", "correct", l.id) +
      (l.changes?.length
        ? "<details><summary>更正记录 " +
          l.changes.length +
          "</summary>" +
          l.changes
            .map(
              (c) =>
                "<p>" +
                local(c.at) +
                " · " +
                money(c.old) +
                " → " +
                money(c.new) +
                " · " +
                esc(c.reason) +
                "</p>",
            )
            .join("") +
          "</details>"
        : "") +
      "</div>";
    html += l.sales
      .map(
        (s) =>
          '<div class="row"><small>' +
          states[s.state] +
          " · " +
          s.qty +
          " 件 " +
          (s.net ? money(s.net) : "") +
          (s.sold ? " · 成交 " + local(s.sold) : "") +
          (s.paid ? " · 到账 " + local(s.paid) : "") +
          "</small>" +
          (["listed", "pending"].includes(s.state)
            ? btn("更新状态", "edit", s.id)
            : "") +
          "</div>",
      )
      .join("");
  }
  $("stock").innerHTML =
    steamPanel() +
    "<h2>手动账本</h2>" +
    html +
    (data.lots.length ? "" : "<p>暂无买入批次</p>") +
    "</div>";
}
function report() {
  if (view !== "report") return;
  const ls = data.lots,
    closed = ls.filter((l) => l.closed),
    days = closed
      .map((l) => (l.closed - l.received) / 86400)
      .sort((a, b) => a - b),
    n = days.length;
  const rate = (a, b) => (b ? ((100 * a) / b).toFixed(1) + "%" : "—");
  let html =
    '<div class="card"><h2>全部已结清 · ' +
    n +
    " 批</h2><strong>" +
    ratio(closed) +
    "</strong>七折达标率 " +
    rate(closed.filter((l) => l.cost * 10 <= l.net * 7).length, n) +
    " · 持有中位数 " +
    (n
      ? ((days[Math.floor(n / 2)] + days[Math.floor((n - 1) / 2)]) / 2).toFixed(
          1,
        ) + " 天"
      : "—") +
    "<p>未售 " +
    total(ls, "left") +
    " 件 · 成本 " +
    money(total(ls, "remaining")) +
    " · 待到账 " +
    money(total(ls, "pending")) +
    "</p>" +
    btn("导出账本 CSV", "export") +
    "</div>";
  for (const [key, title, rows] of [
    ["closed", "按结清月", closed],
    ["received", "按收货月", ls],
  ]) {
    html += '<div class="card"><h2>' + title + "</h2>";
    for (const m of [...new Set(rows.map((l) => local(l[key]).slice(0, 7)))]
      .sort()
      .reverse()) {
      const group = rows.filter((l) => local(l[key]).startsWith(m)),
        done = group.filter((l) => l.closed);
      html += row(
        m + " · " + done.length + " 批结清",
        "<div>" +
          ratio(done) +
          "<small>结清成本占比 " +
          rate(total(done, "cost"), total(group, "cost")) +
          "</small></div>",
      );
    }
    html += (rows.length ? "" : "<p>暂无记录</p>") + "</div>";
  }
  const ready = ls.reduce((sum, l) => sum + due(l), 0);
  const overview =
    '<section class="card"><h2>我的账本 · 全部记录</h2>' +
    (ls.length
      ? row("买入共花了", money(total(ls, "cost"))) +
        row("Steam 钱包已到账", money(total(ls, "net"))) +
        row("已卖出，等待到账", money(total(ls, "pending"))) +
        row("还没卖出", total(ls, "left") + " 件") +
        "<p>" +
        (n
          ? "已结清 " +
            n +
            " 批，平均 " +
            ratio(closed) +
            "。折扣越低，换到同样的钱包余额花费越少。"
          : "有一批全部卖完并到账后，就能看到实际折扣。") +
        "</p>" +
        btn(ready ? "核对 " + ready + " 件可上架物品" : "查看库存", "stock")
      : "<p>还没有买入记录。登记后，这里会显示花费、到账和剩余数量。</p>" +
        btn("登记买入", "buy", "", "primary")) +
    "</section>";
  $("report").innerHTML =
    overview +
    '<details class="reportDetails"><summary>查看趋势、七折记录和月度明细</summary><section id="analytics" class="card"></section>' +
    '<section class="card"><div class="row"><h2>七折观察</h2><select id="period" aria-label="复盘区间"><option value="first">首期 30 天</option><option value="30">近 30 天</option><option value="90">近 90 天</option></select></div><div id="reviewBody"></div></section><h2>实际账本 · 全部历史</h2>' +
    html +
    "</details>";
  analysisForm();
  $("period").value = reportPeriod;
  $("period").onchange = (e) => {
    reportPeriod = e.target.value;
    loadReview();
  };
  loadReview();
}
function more() {
  $("more").innerHTML =
    '<div class="row"><h2>数据与账户</h2>' +
    btn("退出登录", "logout") +
    "</div><p>CSV 最近导入 " +
    local(data.last) +
    '</p><div class="actions">' +
    btn("采集设置", "preferences") +
    btn("管理通知渠道", "manageChannels") +
    btn("查看行情源", "source") +
    btn("补录 Steam 净额", "fee") +
    btn("通知与渠道", "notifications") +
    "</div><h2>观察池</h2>" +
    btn("添加商品", "addWatch") +
    '<input type="search" id="watchSearch" placeholder="搜索商品名或品类" aria-label="搜索观察池"><div id="watches">' +
    data.items
      .map((i) =>
        row(
          name(i.id) +
            "<small>" +
            categories[i.category] +
            " · " +
            (i.enabled
              ? (i.adaptive ? "自动 · " : "") + frequencies[i.mode]
              : "已暂停") +
            " · " +
            (i.target / 1000).toFixed(2) +
            " 折</small>",
          btn("设置", "watch", i.id),
        ),
      )
      .join("") +
    "</div>";
  $("watchSearch").oninput = (e) => {
    for (const r of $("watches").children)
      r.hidden = !r.textContent
        .toLowerCase()
        .includes(e.target.value.toLowerCase());
  };
}
const input = (label, key, value = "", type = "number", attrs = "required") =>
  "<label>" +
  label +
  '<input name="' +
  key +
  '" type="' +
  type +
  '" value="' +
  esc(value) +
  '" ' +
  attrs +
  "></label>";
const select = (label, key, opts) =>
  "<label>" +
  label +
  '<select name="' +
  key +
  '">' +
  opts +
  "</select></label>";
const option = (key, text) =>
  '<option value="' + key + '">' + esc(text) + "</option>";
const moneyInput = (label, key, v = "") =>
  input(label + "（元）", key, v, "number", 'required min="0.01" step="0.01"');
const fen = (x) => Math.round(Number(x) * 100);
function form(title, fields, submit, save) {
  show(
    title,
    '<form id="entry" class="form">' +
      fields +
      '<button class="primary">' +
      submit +
      "</button></form>",
  );
  const form = $("entry");
  form.onsubmit = async (e) => {
    e.preventDefault();
    const button = e.submitter || form.querySelector("button");
    if (button.disabled) return;
    button.disabled = true;
    try {
      const result = await save(Object.fromEntries(new FormData(form)));
      if (result === false) return;
      $("modal").close();
      await refresh();
      message("已保存");
    } catch (e) {
      message(e.message);
    } finally {
      button.disabled = false;
    }
  };
}
function operationId() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) =>
    b.toString(16).padStart(2, "0"),
  ).join("");
}
function purchase(signal = null) {
  if (!data.items.length) return message("请先导入商品");
  const key = operationId();
  form(
    signal ? "登记买入 · 信号 #" + signal.id : "登记买入",
    select(
      "商品",
      "item",
      data.items
        .filter((i) => !signal || signal.item === i.id)
        .map((i) => option(i.id, i.name))
        .join(""),
    ) +
      select(
        "平台",
        "platform",
        signal
          ? option(signal.snapshot.best.platform, signal.snapshot.best.platform)
          : "<option>BUFF</option><option>UU</option><option>C5</option>",
      ) +
      input("买入件数", "qty", 1, "number", 'required min="1"') +
      moneyInput("实付总成本", "cost") +
      input("收货时间 · 上海", "received", dt(current()), "datetime-local") +
      input("可售时间 · 可留空", "available", "", "datetime-local", ""),
    "确认买入",
    (v) => {
      if (
        !confirm(
          item(v.item).name +
            " · 买入 " +
            v.qty +
            " 件，总成本 " +
            money(fen(v.cost)) +
            "，剩余 " +
            v.qty +
            " 件",
        )
      )
        return false;
      return api("lots", {
        signal: signal?.id,
        key,
        item: +v.item,
        platform: v.platform,
        qty: +v.qty,
        cost: fen(v.cost),
        received: seconds(v.received),
        available: seconds(v.available),
      });
    },
  );
}
function sale(id, edit) {
  const l = data.lots.find((l) =>
      edit ? l.sales.some((s) => s.id === id) : l.id === id,
    ),
    s = edit ? l.sales.find((s) => s.id === id) : null;
  const choices = !edit
    ? ["listed", "pending", "paid"]
    : s.state === "listed"
      ? ["pending", "paid", "cancelled"]
      : ["paid"];
  const key = operationId();
  form(
    "销售记录 · #" + l.id,
    "<p>" +
      name(l.item) +
      " · 总成本 " +
      money(l.cost) +
      " · 未售 " +
      l.left +
      " 件</p>" +
      select(
        "状态",
        "state",
        choices.map((x) => option(x, states[x])).join(""),
      ) +
      (s
        ? "<p>" + s.qty + " 件</p>"
        : input(
            "件数",
            "qty",
            1,
            "number",
            'required min="1" max="' + (l.left - l.held) + '"',
          )) +
      moneyInput(
        "本笔净到总额",
        "net",
        s?.net ? (s.net / 100).toFixed(2) : "",
      ) +
      input(
        "成交时间 · 上海",
        "sold",
        dt(s?.sold || current()),
        "datetime-local",
      ) +
      input("到账时间 · 上海", "paid", dt(current()), "datetime-local"),
    "保存记录",
    (v) => {
      const qty = s?.qty || +v.qty;
      const remaining =
        l.left -
        (["paid", "pending"].includes(v.state) && s?.state !== "pending"
          ? qty
          : 0);
      if (
        !confirm(
          states[v.state] +
            " " +
            qty +
            " 件 · 批次成本 " +
            money(l.cost) +
            " · 未售剩余 " +
            remaining +
            " 件" +
            (v.net ? " · 净到 " + money(fen(v.net)) : ""),
        )
      )
        return false;
      const body = {
        key,
        qty,
        state: v.state,
        version: s?.version,
        net: fen(v.net),
        sold: s?.sold || seconds(v.sold),
        paid: seconds(v.paid),
      };
      return edit
        ? api("sales/" + id, body, "PATCH")
        : api("lots/" + id + "/sales", body);
    },
  );
  const f = $("entry").elements;
  function sync() {
    for (const k of ["sold", "net", "paid"]) {
      const hide =
        (k === "paid"
          ? f.state.value !== "paid"
          : !["paid", "pending"].includes(f.state.value)) ||
        (k === "sold" && !!s?.sold);
      f[k].disabled = hide;
      f[k].parentElement.hidden = hide;
    }
  }
  f.state.onchange = sync;
  sync();
}
function fee(bid) {
  form(
    "核实 Steam 净额",
    "<p>CS2 · CNY · 规则 v1。请按 Steam 出售窗口核实单件价格。仅匹配相同买方价，30 天有效。</p>" +
      moneyInput("买方支付", "bid", bid ? (bid / 100).toFixed(2) : "") +
      moneyInput("卖方净到", "net"),
    "保存核费",
    (v) => api("settings", { bid: fen(v.bid), net: fen(v.net) }, "PUT"),
  );
}
function detail(i) {
  chosen = i.id;
  $("pick").value = i.id;
  draw();
  const s = i.quotes.find((q) => q.platform === "STEAM");
  show(
    i.name,
    '<div class="actions">' +
      link("挂刀网核价", "https://www.hangknife.com/#/") +
      btn("复制名称", "copy", i.id) +
      btn("查看趋势", "chart") +
      Object.entries(i.links || {})
        .map(([p, url]) => link("去 " + esc(p) + " 购买", url))
        .join(" ") +
      "</div>" +
      (i.direct?.net
        ? "<p>Steam 最高求购 " +
          (masked
            ? "••••"
            : i.direct.currency + " " + (i.direct.bid / 100).toFixed(2)) +
          " · 人民币 " +
          money(i.direct.cny) +
          " · 预计扣费 " +
          money(i.direct.cny - i.direct.net) +
          " · 净到 " +
          money(i.direct.net) +
          "</p>"
        : "") +
      i.quotes
        .map((q) =>
          row(
            q.platform +
              "<small>" +
              local(q.at) +
              (current() - q.at > 1800 ? " · 过期" : "") +
              "</small>",
            "<div>在售 " +
              money(q.ask) +
              (q.platform === "STEAM"
                ? " · 求购 " + money(q.bid)
                : " · 买费 " + money(q.fee)) +
              "</div>",
          ),
        )
        .join("") +
      "<p>Steam 净到 " +
      money(i.net ?? s?.net) +
      (i.checked ? " · 核费于 " + local(i.checked) : "") +
      " · 目标含费上限 " +
      money(i.ceiling) +
      "</p>" +
      i.choices
        .filter((b) => b.expires >= current())
        .map((b) =>
          row(
            b.platform + " · " + b.ratio + " 折",
            "<small>压力测试 · 净额降 5% 为 " +
              b.down5 +
              " 折，降 10% 为 " +
              b.down10 +
              " 折</small>",
          ),
        )
        .join("") +
      "<p>" +
      esc(i.reason || "") +
      (i.wide ? " · 价差较大" : "") +
      "</p>" +
      (!s?.net ? btn("补录净额", "fee", i.id) : ""),
  );
}
$("upload").onclick = () =>
  form(
    "导入 CSV",
    '<p>UTF-8 · 金额用分 · 带时区时间 · 最多 1 MiB、5000 条。净额须经核实。</p><input aria-label="CSV 文件" type="file" name="file" required accept=".csv">',
    "预览",
    async (v) => {
      const p = await api("import/preview", v.file);
      form(
        "确认导入",
        "<b>共 " +
          p.count +
          " 条 · 预计新增 " +
          p.added +
          " 条</b><p>最多预览 10 条，10 分钟内确认。</p>" +
          p.rows
            .map((q) =>
              row(
                esc(q.name) + "<small>" + local(q.at) + "</small>",
                "<div>" +
                  q.platform +
                  "<small>卖价 " +
                  money(q.ask) +
                  " · 求购 " +
                  money(q.bid) +
                  " · 买费 " +
                  money(q.fee) +
                  " · 净到 " +
                  money(q.net) +
                  "</small></div>",
              ),
            )
            .join(""),
        "确认写入",
        () => api("import/confirm", { id: p.id }),
      );
      return false;
    },
  );
function exportCsv(lots = data.lots, filename = "ledger.csv") {
  const lines = [
    [
      "批次",
      "商品",
      "平台",
      "数量",
      "总成本分",
      "收货",
      "可售",
      "未售",
      "剩余成本分",
      "已到账分",
      "待到账分",
      "结清",
    ],
  ];
  for (const l of lots)
    lines.push([
      l.id,
      item(l.item).name,
      l.platform,
      l.qty,
      l.cost,
      local(l.received),
      local(l.available),
      l.left,
      l.remaining,
      l.net,
      l.pending,
      local(l.closed),
    ]);
  saveCsv(lines, filename);
}
function saveCsv(lines, filename) {
  const csv = lines
    .map((r) =>
      r
        .map(
          (v) =>
            '"' +
            String(v)
              .replace(/^[=+@-]/, "'$&")
              .replaceAll('"', '""') +
            '"',
        )
        .join(","),
    )
    .join("\r\n");
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob(["\ufeff", csv], { type: "text/csv" }));
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
document.addEventListener("click", async (e) => {
  const b = e.target.closest("button");
  if (!b || !data) return;
  if (b.dataset.view) return go(b.dataset.view);
  const id = +b.dataset.id,
    i = item(id);
  try {
    switch (b.dataset.act) {
      case "steamLogin":
        location.assign(await api("steam/login", {}));
        break;
      case "steamSync":
        await syncInventory();
        break;
      case "steamUnlink":
        await api("steam/unlink", {});
        data.steamId = null;
        steamStock = null;
        stock();
        break;
      case "hits":
      case "best":
        $("hit").checked = b.dataset.act === "hits";
        for (const k of ["search", "platform", "category"]) $(k).value = "";
        page = 0;
        go("market");
        $("market").scrollIntoView();
        break;
      case "stock":
      case "report":
        go(b.dataset.act);
        break;
      case "prev":
        page--;
        quotes();
        break;
      case "next":
        page++;
        quotes();
        break;
      case "source":
        showSource();
        break;
      case "poll":
        b.disabled = true;
        try {
          const result = await api("sources/poll", {});
          await refresh();
          if (data) {
            showSource();
            message(result.result);
          }
        } finally {
          b.disabled = false;
        }
        break;
      case "preferences":
        await sourcePreferences();
        break;
      case "manageChannels":
        await manageChannels();
        break;
      case "fee":
        fee(i?.quotes.find((q) => q.platform === "STEAM")?.bid);
        break;
      case "manualQuote":
        manualQuote(i);
        break;
      case "validation":
        await showValidation();
        break;
      case "detail":
        detail(i);
        if (observations(i).length) {
          if (!i.quotes.length)
            $("body").innerHTML =
              '<div class="actions">' +
              link("挂刀网核价", "https://www.hangknife.com/#/") +
              btn("复制名称", "copy", i.id) +
              btn("查看行情源", "source") +
              "</div>";
          $("body").insertAdjacentHTML("beforeend", observationDetails(i));
        }
        $("body").insertAdjacentHTML(
          "beforeend",
          '<section id="prices">读取走势…</section>',
        );
        showSeries($("prices"), i, true, version);
        break;
      case "chart":
        $("modal").close();
        $("trend").scrollIntoView();
        $("days").focus();
        break;
      case "addWatch":
        form(
          "添加商品",
          input(
            "Steam 市场英文全名（枪皮需包含磨损）",
            "name",
            "",
            "text",
            "required maxlength=512",
          ) +
            '<label>品类<select name="category">' +
            Object.entries(categories)
              .map(
                ([key, label]) =>
                  '<option value="' + key + '">' + label + "</option>",
              )
              .join("") +
            "</select></label>" +
            modeField("daily"),
          "加入观察池",
          (v) => api("watchlist", v, "PUT"),
        );
        break;
      case "watch":
        form(
          i.name,
          modeField(i.adaptive ? "auto" : i.mode) +
            input(
              "目标折数",
              "target",
              i.target / 1000,
              "number",
              'required min="0.01" max="10" step="0.01"',
            ) +
            '<label class="check"><input type="checkbox" name="enabled" ' +
            (i.enabled ? "checked" : "") +
            ">启用观察</label>",
          "保存",
          (v) =>
            api(
              "watchlist",
              {
                item: id,
                target: Math.round(+v.target * 1000),
                mode: v.mode,
                enabled: !!v.enabled,
              },
              "PUT",
            ),
        );
        break;
      case "copy":
        try {
          await navigator.clipboard.writeText(i.name);
          message("已复制商品名");
        } catch {
          window.prompt("请手动复制商品名", i.name);
        }
        break;
      case "buy":
        purchase();
        break;
      case "sale":
        sale(id, false);
        break;
      case "edit":
        sale(id, true);
        break;
      case "notifications":
        await notifications();
        break;
      case "correct":
        correctCost(id);
        break;
      case "analysisCsv":
        exportAnalysis();
        break;
      case "reviewSignal":
        reviewForm(reviewData.signals.find((s) => s.id === id));
        break;
      case "linkPurchase":
        purchase(reviewData.signals.find((s) => s.id === id));
        break;
      case "exportReview":
        exportReview();
        break;
      case "export":
        if (!masked || confirm("导出包含实际金额，继续？")) exportCsv();
        break;
      case "logout":
        await api("logout", {});
        location.reload();
        break;
    }
  } catch (e) {
    message(e.message);
  }
});
setInterval(() => {
  if (
    data &&
    !data.onboarding &&
    !document.hidden &&
    data.items.some((i) =>
      i.choices.some((b) => b.expires < current() && !b.stale),
    )
  ) {
    for (const i of data.items)
      for (const b of i.choices) b.stale = b.expires < current();
    const active = document.activeElement;
    const id = active.dataset.id;
    summary();
    quotes();
    if (active.dataset.act === "detail" && id)
      document
        .querySelector('#quotes [data-id="' + id + '"]')
        ?.focus({ preventScroll: true });
  }
}, 1000);

function sourceLabel() {
  if (offline) return "监控状态未知";
  const s = data.source;
  if (!s.configured) return "Steam 自动查询 · 未接入 SteamDT";
  if (!s.active.length) return "SteamDT · 观察已暂停";
  if (s.paused) return "SteamDT · 采集暂停";
  if (s.failures) return "SteamDT · 采集异常";
  return "SteamDT · " + (s.last ? "自动观察" : "等待采样");
}
function observations(i) {
  return (data.source.samples || []).filter((q) => q.name === i.name);
}
function rawPrice(v) {
  return v == null ? "—" : masked ? "••••" : esc(v);
}
function ageLabel(q) {
  if (!q?.at) return "缺源时间";
  const age = current() - q.at;
  if (age < 0) return "时间异常";
  return (age > 1800 ? "过期 · " : "") + Math.floor(age / 60) + " 分钟前";
}
function problems(qs) {
  const steam = qs.find((q) => q.platform === "STEAM");
  if (!steam) return "缺 Steam 报价";
  const issues = [];
  if (!steam.bid) issues.push("缺 Steam 求购");
  if (!steam.at || current() - steam.at > 1800 || steam.at > current())
    issues.push(ageLabel(steam).split(" · ")[0]);
  if (
    !issues.length &&
    !qs.some(
      (q) =>
        q.platform !== "STEAM" &&
        q.ask &&
        q.at &&
        current() >= q.at &&
        current() - q.at <= 1800 &&
        Math.abs(steam.at - q.at) <= 900,
    )
  )
    issues.push("无同步买入价");
  return (
    issues.join(" · ") ||
    (!data.source.fees.some((f) => f != null) ? "币种与费用待核" : "待核费")
  );
}
function observationDetails(i) {
  const qs = observations(i);
  if (!qs.length) return "";
  const rows = ["BUFF", "UU", "C5", "STEAM"]
    .map((p) => {
      const q = qs.find((x) => x.platform === p);
      return row(
        "<b>" + p + "</b><small>" + (q ? local(q.at) : "本轮缺失") + "</small>",
        q
          ? "<div>在售 " +
              rawPrice(q.ask) +
              " · 求购 " +
              rawPrice(q.bid) +
              (q.bidState ? "（" + esc(q.bidState) + "）" : "") +
              "<small>" +
              ageLabel(q) +
              " · 在售数 " +
              (q.sellCount ?? "—") +
              " · 求购数 " +
              (q.biddingCount ?? "—") +
              "</small></div>"
          : "—",
      );
    })
    .join("");
  return (
    "<h2>SteamDT 原始观察</h2>" +
    btn("手工核实净到", "manualQuote", i.id, "primary") +
    "<p>原始数值不代表人民币净到。零价按缺失处理。</p>" +
    rows +
    '<p class="warn">' +
    (i.direct?.net
      ? "已使用 Steam 直查求购估算净到"
      : i.source === "SteamDT" && !i.reason
        ? "已匹配核费"
        : problems(qs)) +
    "</p>"
  );
}
function showSource() {
  const s = data.source,
    d = s.day;
  let html =
    "<p>" +
    sourceLabel() +
    " · 密钥" +
    (s.configured ? "已配置" : "未配置") +
    "</p>";
  html += btn("采集设置", "preferences") + btn("48 小时行情验证", "validation");
  if (!s.configured) {
    show(
      "行情源",
      html + "<p>请在「更多 → 采集设置」添加密钥。CSV 仍可使用。</p>",
    );
    return;
  }
  html +=
    "<p>最近成功 " +
    local(s.last) +
    " · " +
    (s.paused ? esc(s.paused) : "下次计划 " + local(s.next)) +
    '</p><div class="actions">' +
    btn("立即采集", "poll", "", "primary") +
    "<small>每 " +
    s.interval / 60 +
    " 分钟采集 · 手动与自动共用限额</small></div>";
  html +=
    "<h2>最近 24 小时</h2><p>请求成功 " +
    d.ok +
    " / " +
    d.runs +
    " 轮 · 同步双侧 " +
    d.fresh +
    " / " +
    d.expected +
    " 个商品样本 · 可净算 " +
    d.priced +
    " 个</p><p>按已完成的采样统计，含手动采集。此处仅统计 SteamDT 原始采样，另行直查的 Steam 报价不计入。</p>";
  if (s.day.ok)
    html +=
      "<p>成功轮次缺失统计 · Steam 求购 " +
      s.health.missingBid +
      " · 买入卖价 " +
      s.health.missingAsk +
      " · 来源时间 " +
      s.health.missingTime +
      "</p>";
  if (s.health.peak)
    html +=
      "<p>容器运行期内存峰值 " +
      (s.health.peak / 1048576).toFixed(1) +
      " MiB</p>";
  if (s.active.length)
    html += "<p>正在采样 · " + s.active.map(esc).join("、") + "</p>";
  else html += "<p>所有观察商品均已暂停。</p>";
  for (const i of data.items.filter((i) => observations(i).length))
    html +=
      "<details open><summary>" +
      name(i.id) +
      "</summary>" +
      observationDetails(i) +
      "</details>";
  html +=
    "<h2>最近采集</h2>" +
    s.runs
      .map((r) =>
        row(
          local(r.at) +
            " · " +
            (r.manual ? "手动" : "自动") +
            "<small>双侧 " +
            r.fresh +
            "/" +
            r.expected +
            " · 可净算 " +
            r.priced +
            "</small>",
          "<div>" + esc(r.result) + "<small>" + r.ms + " ms</small></div>",
        ),
      )
      .join("");
  html +=
    "<h2>站内提醒</h2>" +
    (s.alerts
      .map((a) =>
        a.snapshot.source === "steam-direct"
          ? dealLine(a)
          : row(
              esc(a.name) + "<small>" + local(a.at) + "</small>",
              esc(a.snapshot.best.platform) +
                " · " +
                esc(a.snapshot.best.ratio) +
                " 折",
            ),
      )
      .join("") || "<p>暂无达标提醒</p>");
  show("SteamDT 行情源", html);
}
let checking = false;
async function checkUpdate() {
  if (
    checking ||
    !data ||
    document.hidden ||
    $("modal").open ||
    $("drawer").open
  )
    return;
  checking = true;
  try {
    if (!data.onboarding && ["market", "home"].includes(view)) {
      const g = generation;
      const snapshot = await api("dashboard");
      if (
        snapshot &&
        g === generation &&
        !$("modal").open &&
        !$("drawer").open &&
        ["market", "home"].includes(view)
      ) {
        if (data.revision !== snapshot.revision) clearTrend();
        data = snapshot;
        started = Date.now();
        offline = false;
        $("notice").hidden = true;
        render();
      }
      return;
    }
    const revision = await api("revision");
    if (data && revision !== data.revision) {
      const source = await api("sources");
      if (data) showDeals(source);
    }
    if (!data || document.hidden) return;
    if (!offline && revision !== data.revision) {
      $("notice").hidden = false;
      $("notice").textContent = "有更新，点击刷新查看最新快照。";
    }
  } catch {
    if (data) unavailable();
  } finally {
    checking = false;
  }
}
setInterval(checkUpdate, 15000);
document.addEventListener("visibilitychange", checkUpdate);

let reportPeriod = "first",
  reviewSeq = 0,
  reviewData = null;
const percentage = (a, b) => (b ? ((100 * a) / b).toFixed(1) + "%" : "未知");
const fraction = (a, b) => percentage(a, b) + "（" + a + "/" + b + "）";
const reviewTime = (t) =>
  t ? local(t) + ":" + new Date(t * 1000).toISOString().slice(17, 19) : "—";
function reviewPlot(samples) {
  const valid = samples.filter((s) => s.first && s.discount);
  if (!valid.length) return '<p class="empty">暂无可配对的成熟信号</p>';
  const numbers = valid.flatMap((s) => [+s.snapshot.best.ratio, +s.discount]);
  const low = Math.min(...numbers, 7) - 0.1,
    high = Math.max(...numbers, 7) + 0.1;
  const x = (v) => 13 + ((v - low) / (high - low)) * 274;
  const height = valid.length * 23 + 4;
  return (
    '<div class="row"><small>● 信号时　◇ 7 天后　┊ 七折</small><small>每行对应同一信号，越左折数越低</small></div><div class="scroll"><svg class="paired" role="img" aria-label="按信号配对的折扣，具体金额见下方记录" viewBox="0 0 300 ' +
    height +
    '"><path d="M' +
    x(7) +
    " 0V" +
    height +
    '" stroke="var(--good)" stroke-dasharray="3 3"/>' +
    valid
      .map((s, k) => {
        const a = x(+s.snapshot.best.ratio),
          b = x(+s.discount),
          y = 13 + k * 23;
        return (
          "<g><title>#" +
          s.id +
          " " +
          esc(s.name) +
          " · " +
          s.snapshot.best.ratio +
          " → " +
          s.discount +
          ' 折</title><path stroke="var(--muted)" d="M' +
          a +
          " " +
          y +
          "H" +
          b +
          '"/><circle cx="' +
          a +
          '" cy="' +
          y +
          '" r="3.6" fill="var(--blue)"/><path d="M' +
          b +
          " " +
          (y - 6) +
          'l6 6 -6 6 -6 -6Z" fill="none" stroke="var(--good)" stroke-width="1.8"/></g>'
        );
      })
      .join("") +
    '</svg></div><div class="row"><small>' +
    low.toFixed(2) +
    " 折</small><small>" +
    high.toFixed(2) +
    " 折</small></div>"
  );
}
function reviewEntry(s) {
  const b = s.snapshot.best;
  const linked = data.lots
    .filter((l) => l.signal === s.id)
    .map((l) => "#" + l.id);
  return (
    '<div class="line"><div class="row"><b>#' +
    s.id +
    " " +
    esc(s.name) +
    '</b><b class="' +
    (s.state === "七折达标" ? "good" : "muted") +
    '">' +
    s.state +
    "</b></div><p>" +
    reviewTime(s.at) +
    " · " +
    esc(b.platform) +
    " · " +
    b.ratio +
    " 折" +
    (s.first && s.discount ? " → " + s.discount + " 折" : "") +
    "</p><details><summary>信号快照与核价记录</summary><p>含费 " +
    money(b.cost) +
    " · 买方费用 " +
    money(b.fee) +
    " · 净到 " +
    money(b.net) +
    " · 当时目标 " +
    (s.snapshot.target / 1000).toFixed(2) +
    " 折 · 规则 v" +
    (s.snapshot.version || 1) +
    "</p><p>买入源时间 " +
    reviewTime(b.at) +
    " · Steam 源时间 " +
    reviewTime(s.snapshot.steamAt) +
    "</p>" +
    (s.first
      ? "<p>到期 " +
        reviewTime(s.due) +
        " · 观察 60 分钟</p>" +
        (s.discount
          ? "<p>模拟净到 " +
            money(s.net) +
            " · 源时间 " +
            reviewTime(s.sourceAt) +
            " · 采集 " +
            reviewTime(s.fetchedAt) +
            "</p>"
          : "")
      : "<p>同商品当天仅首条信号纳入模拟统计。</p>") +
    (s.checked
      ? "<p>" +
        reviewTime(s.checked) +
        " · " +
        esc(s.result) +
        (s.qty ? " · " + s.qty + " 件 / " + money(s.total) : "") +
        "</p>"
      : "") +
    (linked.length ? "<p>关联批次 " + linked.join("、") + "</p>" : "") +
    '</details><div class="actions">' +
    btn(s.result || "记录核价", "reviewSignal", s.id) +
    btn("关联买入", "linkPurchase", s.id) +
    "</div></div>"
  );
}
function reviewCards(r) {
  const a = r.actual,
    b = r.before,
    c = r.after;
  const summary = (title, main, sub) =>
    "<article><small>" +
    title +
    "</small><strong>" +
    main +
    "</strong><small>" +
    sub +
    "</small></article>";
  const enough = r.enough
    ? "已达到最低样本和覆盖门槛，仍需结合实际结清判断。"
    : "证据不足。至少需要 20 个有效模拟样本和 80% 的模拟覆盖率。";
  const count = r.coverage;
  const ongoing =
    r.now < r.to
      ? "观察期进行中"
      : r.now < r.completeAt
        ? "等待最后一批信号成熟"
        : "观察窗口已结束";
  return (
    "<p>" +
    reviewTime(r.from) +
    " 至 " +
    reviewTime(r.to) +
    " 前 · 上海时间 · " +
    ongoing +
    "</p>" +
    "<p>最晚成熟时间 " +
    reviewTime(r.completeAt) +
    " · 机会 " +
    r.days +
    " 天 · " +
    r.signals.length +
    " 条信号 · 人工记录 " +
    r.reviewed +
    " 条 · 外部送达未验证</p>" +
    '<div class="review-metrics">' +
    summary(
      "信号时七折达标",
      percentage(b.hit, b.n),
      b.hit + " / " + b.n + " 个商品日首条信号",
    ) +
    summary(
      "7 天模拟达标",
      percentage(c.hit, c.n),
      c.hit + " / " + c.n + " 个有效样本",
    ) +
    summary(
      "模拟覆盖率",
      percentage(c.n, r.mature),
      c.n + " / " + r.mature + " 个成熟样本",
    ) +
    summary(
      "实际结清折扣",
      a.n ? a.ratio + " 折" : "尚未验证",
      a.n ? "七折达标 " + fraction(a.hit, a.n) : "期间无结清批次",
    ) +
    "</div>" +
    '<p class="' +
    (r.enough ? "muted" : "warn") +
    '">' +
    enough +
    "</p>" +
    "<p>固定以七折为基准，模拟按信号日归属，实际按最后到账日归属。模拟不计入账本。</p>" +
    '<section class="line"><h2>7 天后模拟</h2><p>等待成熟 ' +
    r.pending +
    " · 缺测 " +
    r.missing +
    " · 有效 " +
    c.n +
    " · 中位折数 " +
    (c.median ? c.median + " 折" : "—") +
    " · P90 " +
    (c.p90 ? c.p90 + " 折" : "—") +
    "</p>" +
    reviewPlot(r.signals) +
    "<details><summary>配对数据表</summary>" +
    chartTable(
      ["信号", "商品", "提醒折数", "7 天后折数"],
      r.signals
        .filter((s) => s.first && s.discount)
        .map((s) => [s.id, esc(s.name), s.snapshot.best.ratio, s.discount]),
    ) +
    "</details>" +
    "</section>" +
    '<section class="line"><h2>数据覆盖</h2><p>' +
    (count.length
      ? count.every((x) => x.sufficient)
        ? "报价和核费覆盖均已达到 90% 检查线。"
        : "数据覆盖不足，暂无信号不能说明没有机会。"
      : "等待首次定时采集。") +
    "</p>" +
    count
      .map(
        (x) =>
          "<details><summary>" +
          esc(x.name) +
          " · " +
          x.platform +
          "　报价 " +
          fraction(x.paired, x.expected) +
          "　核费 " +
          fraction(x.priced, x.paired) +
          "</summary><p>应采 " +
          x.expected +
          " 轮 · 实采 " +
          x.attempts +
          " · 达到当时目标 " +
          x.hits +
          " · 信号 " +
          x.signals +
          " · 人工记录 " +
          x.checked +
          "</p><p>未采 " +
          (x.expected - x.attempts) +
          " 轮　" +
          x.reasons.map((v) => esc(v.label) + " " + v.n).join("　") +
          "</p></details>",
      )
      .join("") +
    "</section>" +
    '<div class="row"><h2>信号记录</h2>' +
    btn("导出复盘 CSV", "exportReview") +
    "</div>" +
    (r.signals.length
      ? '<div class="signal-list">' +
        r.signals.map(reviewEntry).join("") +
        "</div>"
      : "<p>期间没有真实信号。CSV 演示数据不会生成信号。</p>")
  );
}
async function loadReview() {
  const seq = ++reviewSeq;
  reviewData = null;
  const holder = $("reviewBody");
  holder.textContent = "加载复盘数据…";
  try {
    const r = await api("review?period=" + reportPeriod);
    if (seq !== reviewSeq || !data || view !== "report") return;
    reviewData = r;
    holder.innerHTML = reviewCards(r);
  } catch (e) {
    holder.textContent = "复盘加载失败，请刷新重试。" + e.message;
  }
}
function reviewForm(s) {
  const states = ["已核价", "价格已变", "数量不足", "已买入", "跳过"];
  form(
    "记录核价 · #" + s.id,
    "<p>" +
      esc(s.name) +
      " · " +
      s.snapshot.best.platform +
      " · " +
      s.snapshot.best.ratio +
      " 折。核价记录不改动库存，买入请另行关联批次。</p>" +
      select("核价结果", "result", states.map((t) => option(t, t)).join("")) +
      input(
        "试算数量（可选）",
        "qty",
        s.qty || "",
        "number",
        'min="1" step="1"',
      ) +
      input(
        "含费总额（元，可选）",
        "total",
        s.total ? (s.total / 100).toFixed(2) : "",
        "number",
        'min="0.01" step="0.01"',
      ),
    "保存记录",
    (v) => {
      if (Boolean(v.qty) !== Boolean(v.total))
        throw Error("请同时填写数量和总额，或同时留空");
      return api("signals/" + s.id + "/review", {
        version: s.version,
        result: v.result,
        qty: v.qty ? +v.qty : null,
        total: v.total ? fen(v.total) : null,
      });
    },
  );
  $("entry").elements.result.value = s.result || "已核价";
}
function exportReview() {
  const r = reviewData;
  if (!r || (masked && !confirm("导出包含实际金额，继续？"))) return;
  const rows = [
    [
      "起始时间（上海）",
      "截止时间（不含）",
      "信号编号",
      "商品",
      "平台",
      "信号时间",
      "当日首条",
      "规则版本",
      "当时目标基点",
      "含费分",
      "净到分",
      "信号折数",
      "到期时间",
      "模拟状态",
      "模拟源时间",
      "采集时间",
      "模拟净到分",
      "模拟折数",
      "核价时间",
      "核价结果",
      "试算数量",
      "试算总额分",
      "关联批次",
    ],
  ];
  for (const s of r.signals) {
    const b = s.snapshot.best;
    rows.push([
      reviewTime(r.from),
      reviewTime(r.to),
      s.id,
      s.name,
      b.platform,
      reviewTime(s.at),
      s.first ? "是" : "否",
      s.snapshot.version || 1,
      s.snapshot.target,
      b.cost,
      b.net,
      b.ratio,
      reviewTime(s.due),
      s.state,
      reviewTime(s.first && s.sourceAt),
      reviewTime(s.first && s.fetchedAt),
      s.first ? (s.net ?? "") : "",
      s.first ? (s.discount ?? "") : "",
      reviewTime(s.checked),
      s.result || "",
      s.qty || "",
      s.total || "",
      data.lots
        .filter((l) => l.signal === s.id)
        .map((l) => l.id)
        .join("|"),
    ]);
  }
  saveCsv(rows, "review-" + reportPeriod + ".csv");
}

function correctCost(id) {
  const l = data.lots.find((x) => x.id === id);
  form(
    "更正批次 #" + id + " 总成本",
    "<p>" +
      name(l.item) +
      " · 原总成本 " +
      money(l.cost) +
      "。更正会重算结清折扣并保留历史。</p>" +
      moneyInput("新总成本", "cost") +
      input("更正原因", "reason", "", "text", 'required maxlength="100"'),
    "确认更正",
    (v) =>
      api(
        "lots/" + id + "/cost",
        { previous: l.cost, cost: fen(v.cost), reason: v.reason },
        "PATCH",
      ),
  );
}
const eventNames = {
  deal: "达标",
  priority: "优先达标",
  due: "库存到期",
  fault: "故障与恢复",
  weekly: "周报",
  monthly: "月报",
};
const kinds = {
  qq_official: "官方 QQ",
  onebot: "OneBot 11",
  smtp: "邮件",
  telegram: "Telegram",
  bark: "Bark",
  webhook: "Webhook",
};
async function notifications() {
  const s = await api("notifications/log");
  const external = s.channels.some((c) => c.verified && c.active && c.allowed);
  show(
    "通知与渠道",
    '<div class="row"><b class="good">站内通知已开启</b><button id="reloadChannels">刷新状态</button></div><p class="warn">' +
      (external ? "已启用本人确认的外部渠道" : "外部提醒不可用") +
      "</p><p>" +
      esc(s.warning) +
      "</p>" +
      btn("管理通知渠道", "manageChannels") +
      (s.error ? '<p class="warn">' + esc(s.error) + "</p>" : "") +
      (s.channels.length
        ? s.channels
            .map(
              (c, n) =>
                '<section class="line"><div class="row"><b>' +
                kinds[c.kind] +
                " · " +
                esc(c.id) +
                "</b><span>" +
                esc(c.state) +
                "</span></div><p>" +
                esc(c.mask) +
                " · " +
                (c.active
                  ? "已订阅"
                  : c.allowed
                    ? "未启用订阅"
                    : "文件中关闭，仅限测试") +
                "</p><p>最近接受 " +
                local(c.last) +
                '</p><div class="actions" data-channel="' +
                n +
                '"><button data-op="test">发送测试</button>' +
                (c.state === "平台已接受"
                  ? '<button class="primary" data-op="confirm">本人已收到</button>'
                  : "") +
                '<button data-op="routes">订阅与顺序</button>' +
                (c.verified
                  ? '<button data-op="revoke">撤销验证</button>'
                  : "") +
                "</div></section>",
            )
            .join("")
        : '<div class="empty">尚未配置外部渠道<br>请在「更多 → 管理通知渠道」添加。</div>') +
      '<section class="line"><h2>通知记录</h2>' +
      (s.logs
        .map((l) =>
          row(
            "<b>" +
              esc(l.title) +
              "</b><small>" +
              local(l.at) +
              " · " +
              esc(l.channel || "站内") +
              "</small><p>" +
              esc(masked && l.kind !== "test" ? "正文已隐藏" : l.text) +
              "</p>",
            "<div>" +
              esc(l.state || "已记录") +
              (l.state === "等待"
                ? "<small>下次尝试 " + local(l.next) + "</small>"
                : "") +
              "</div>",
          ),
        )
        .join("") || "<p>暂无通知</p>") +
      "</section>",
  );
  $("reloadChannels").onclick = () =>
    notifications().catch((e) => message(e.message));
  for (const b of $("body").querySelectorAll("[data-op]"))
    b.onclick = async () => {
      const c = s.channels[+b.parentElement.dataset.channel],
        op = b.dataset.op;
      if (op === "routes") return routeForm(c, s.policy);
      const prompt = {
        test: "仅向该目标发送一条测试消息？重新测试会暂停本渠道的日常订阅。",
        confirm: "请确认本人已在该目标收到本次测试消息。",
        revoke: "撤销验证并取消该渠道待发通知？",
      }[op];
      if (!confirm(c.id + " · " + c.mask + "\n" + prompt)) return;
      b.disabled = true;
      try {
        await api("notifications/" + op, {
          id: c.id,
          mask: c.mask,
          tested: c.tested,
        });
        await notifications();
        if (op === "test")
          message("测试已入队。请稍后刷新状态并核对实际收件。");
      } catch (e) {
        message(e.message);
        b.disabled = false;
      }
    };
}
function routeForm(c, policy) {
  const events = Object.entries(eventNames).filter(
    ([k]) => !c.group || ["deal", "priority"].includes(k),
  );
  show(
    "订阅与顺序",
    '<form class="form" id="routing"><p>' +
      esc(c.id) +
      " · " +
      esc(c.mask) +
      '</p><label class="toggle"><input name="active" type="checkbox" ' +
      (c.active ? "checked " : "") +
      (c.verified && c.allowed ? "" : "disabled") +
      '>启用日常通知</label><p>渠道可用且本人确认后才可开启。群组仅允许折扣消息。保存会取消该渠道旧任务。</p><div class="actions">' +
      events
        .map(
          ([k, title]) =>
            '<label class="toggle"><input name="event" type="checkbox" value="' +
            k +
            '" ' +
            (c.events.includes(k) ? "checked" : "") +
            ">" +
            title +
            "</label>",
        )
        .join("") +
      "</div>" +
      select(
        "全局策略",
        "policy",
        option("fallback", "顺序备用") + option("all", "全部已订阅渠道"),
      ) +
      input(
        "优先顺序（数字小优先）",
        "priority",
        c.priority,
        "number",
        'min="0" max="999" required',
      ) +
      input(
        "静默开始小时 · 上海时间",
        "start",
        c.start,
        "number",
        'min="0" max="23" required',
      ) +
      input(
        "静默结束小时 · 相同表示不静默",
        "end",
        c.end,
        "number",
        'min="0" max="23" required',
      ) +
      '<button class="primary">保存订阅</button></form>',
  );
  const f = $("routing");
  f.elements.policy.value = policy;
  f.onsubmit = async (e) => {
    e.preventDefault();
    const vals = new FormData(f);
    try {
      await api(
        "notifications/routes",
        {
          id: c.id,
          mask: c.mask,
          events: vals.getAll("event"),
          active: vals.has("active"),
          policy: vals.get("policy"),
          priority: +vals.get("priority"),
          start: +vals.get("start"),
          end: +vals.get("end"),
        },
        "PUT",
      );
      await notifications();
    } catch (e) {
      message(e.message);
    }
  };
}
let analysisRequest = 0,
  analysisData,
  analysisFilters = { range: "30", category: "", item: "", platform: "" };
function analysisForm() {
  const f = analysisFilters,
    host = $("analytics");
  const dates = local(current()).slice(0, 10);
  host.innerHTML =
    '<div class="row"><h2>长期分析</h2><div class="actions"><button id="quickReview">七折观察 ↓</button><button data-act="analysisCsv">导出分析 CSV</button></div></div><form id="analysisFilters" class="actions">' +
    select(
      "区间",
      "range",
      Object.entries({
        7: "近 7 天",
        30: "近 30 天",
        90: "近 90 天",
        365: "近一年",
        all: "全部",
        custom: "自定义",
      })
        .map(([v, t]) => option(v, t))
        .join(""),
    ) +
    select(
      "品类",
      "category",
      option("", "全部品类") +
        option("case", "武器箱") +
        option("capsule", "胶囊") +
        option("package", "礼包") +
        option("terminal", "密封终端") +
        option("skin", "枪皮"),
    ) +
    select(
      "商品",
      "item",
      option("", "全部商品") +
        data.items.map((i) => option(i.id, i.name)).join(""),
    ) +
    select(
      "买入平台",
      "platform",
      option("", "全部平台") + option("BUFF", "BUFF") + option("UU", "UU"),
    ) +
    input(
      "开始",
      "from",
      f.from || dates,
      "date",
      'required max="' + dates + '"',
    ) +
    input("结束", "to", f.to || dates, "date", 'required max="' + dates + '"') +
    '<button class="primary">查询</button></form><div id="analysisBody"></div>';
  $("quickReview").onclick = () => $("period").focus();
  const form = $("analysisFilters");
  for (const [k, v] of Object.entries(f)) form.elements[k].value = v;
  function toggle() {
    for (const k of ["from", "to"])
      form.elements[k].parentElement.hidden =
        form.elements.range.value !== "custom";
  }
  form.elements.range.onchange = toggle;
  toggle();
  form.onsubmit = (e) => {
    e.preventDefault();
    analysisFilters = Object.fromEntries(new FormData(form));
    loadAnalysis();
  };
  loadAnalysis();
}
async function loadAnalysis() {
  const seq = ++analysisRequest,
    f = analysisFilters,
    params = new URLSearchParams();
  for (const k of ["item", "platform", "category"])
    if (f[k]) params.set(k, f[k]);
  if (f.range === "custom") {
    params.set("from", f.from);
    params.set("to", f.to);
  } else
    params.set(
      "from",
      f.range === "all"
        ? "all"
        : local(current() - (+f.range - 1) * 86400).slice(0, 10),
    );
  analysisData = null;
  const box = $("analysisBody");
  box.textContent = "正在读取汇总…";
  try {
    const r = await api("analytics?" + params);
    if (seq !== analysisRequest || !data || view !== "report") return;
    analysisData = r;
    const l = r.ledger,
      s = r.simulation,
      platform = f.platform || "UU";
    const label = (t, v, sub) =>
      "<article><small>" +
      t +
      "</small><strong>" +
      v +
      "</strong><small>" +
      sub +
      "</small></article>";
    const rates =
      r.paired && r.paired >= 0.9 * r.expected && r.priced >= 0.9 * r.paired;
    const monthRows = l.months
      .map((m) =>
        row(
          "<b>" +
            m.month +
            "</b><p>支出 " +
            money(m.spent) +
            " · 到账 " +
            money(m.paid) +
            "</p><p>购入批次期末未售成本 " +
            money(m.remaining) +
            "</p>",
          "<div>" +
            (m.ratio ? m.ratio + " 折" : "暂无结清") +
            "<small>结清 " +
            m.closed +
            " 批 · 持有中位数 " +
            (m.days == null ? "—" : m.days.toFixed(1) + " 天") +
            "</small></div>",
        ),
      )
      .join("");
    const trends = r.months
      .sort((a, b) => b.month.localeCompare(a.month))
      .map((m) =>
        row(
          m.month +
            " · " +
            name(m.item) +
            " / " +
            m.platform +
            "<p>有效 " +
            m.stats.days +
            " 天 · 七折达标 " +
            m.stats.seven +
            " 天</p>",
          "<div>日中位数的中位数 " +
            (m.stats.median == null ? "—" : m.stats.median.toFixed(2) + " 折") +
            "<small>报价覆盖 " +
            fraction(m.stats.paired, m.stats.expected) +
            "</small></div>",
        ),
      )
      .join("");
    const span = (o, price) =>
      [o.min, o.median, o.max]
        .map((x) => (x == null ? "—" : price ? money(x) : x.toFixed(2)))
        .join(" / ");
    box.innerHTML =
      "<small>" +
      (f.range === "all" ? "全部历史" : r.from + " 至 " + r.to) +
      ' · 上海时间</small><div class="review-metrics">' +
      label(
        "实际综合折扣",
        l.ratio ? l.ratio + " 折" : "—",
        "七折达标 " + fraction(l.hits, l.n),
      ) +
      label("已结清", l.n + " 批", "成本 " + money(l.cost)) +
      label("期末未售成本", money(l.remaining), "待到账 " + money(l.pending)) +
      label(
        "报价覆盖率",
        percentage(r.paired, r.expected),
        r.paired + " / " + r.expected + " 轮",
      ) +
      '</div><p class="' +
      (rates ? "muted" : "warn") +
      '">核费覆盖 ' +
      fraction(r.priced, r.paired) +
      (rates ? "" : " · 数据覆盖不足") +
      "</p>" +
      '<div id="visuals"></div><details open><summary>真实账本 · 按月现金流与结清</summary><div class="scroll">' +
      (monthRows || "<p>本期无交易流水</p>") +
      "</div></details>" +
      "<details open><summary>模拟信号 · 按信号日</summary><p>首条信号 " +
      s.count +
      " · 成熟 " +
      s.mature +
      " · 缺测 " +
      (s.mature - s.valid) +
      " · 七折达标 " +
      fraction(s.hits, s.valid) +
      "</p></details>" +
      "<details open><summary>行情趋势 · 按月</summary><p>共同样本 " +
      r.common +
      " 轮 · " +
      platform +
      " 最低价占比 " +
      percentage(r.wins, r.common) +
      " · 对 BUFF 差价中位数 " +
      money(r.diff) +
      '</p><small>仅比较同轮含费价格，并列平分。原始数据过期后不反推差价。仅统计已核实的自动行情。</small><div class="scroll">' +
      (trends || "暂无有效汇总") +
      "</div></details>" +
      '<details><summary>每日明细 · 最低 / 中位 / 最高</summary><div class="scroll">' +
      (r.days
        .filter((d) => d.samples)
        .map(
          (d) =>
            '<div class="line">' +
            d.day +
            " · " +
            name(d.item) +
            " · " +
            d.platform +
            "<p>含费 " +
            span(d.cost, true) +
            " · 净到 " +
            span(d.net, true) +
            " · 折数 " +
            span(d.ratio, false) +
            "</p></div>",
        )
        .join("") || "暂无可净算样本，超过一年请缩小日期范围。") +
      "</div></details>";
    analysisCharts(r, f);
  } catch (e) {
    if (seq === analysisRequest) box.textContent = e.message;
  }
}
function exportAnalysis() {
  const r = analysisData,
    f = analysisFilters;
  if (!r || (masked && !confirm("导出包含实际金额，继续？"))) return;
  const rows = [
    [
      "起始日",
      "截止日",
      "时区",
      "品类",
      "商品",
      "平台",
      "月份",
      "支出分",
      "到账分",
      "购入批次期末未售成本分",
      "结清批次",
      "结清成本分",
      "结清净到分",
      "综合折数",
      "七折批次",
      "持有中位天数",
    ],
  ];
  for (const m of r.ledger.months)
    rows.push([
      r.from,
      r.to,
      "Asia/Shanghai",
      f.category || "全部",
      item(f.item)?.name || "全部",
      f.platform || "全部",
      m.month,
      m.spent,
      m.paid,
      m.remaining,
      m.closed,
      m.cost,
      m.net,
      m.ratio ?? "",
      m.hits,
      m.days ?? "",
    ]);
  rows.push(
    [],
    ["信号样本", "成熟", "有效", "七折达标"],
    [
      r.simulation.count,
      r.simulation.mature,
      r.simulation.valid,
      r.simulation.hits,
    ],
    [],
    [
      "月份",
      "商品",
      "平台",
      "应采",
      "双侧",
      "核费",
      "有效天",
      "七折天",
      "每日中位折数的中位数",
      "共同样本",
      "最低价计次",
    ],
  );
  for (const m of r.months)
    rows.push([
      m.month,
      item(m.item).name,
      m.platform,
      m.stats.expected,
      m.stats.paired,
      m.stats.priced,
      m.stats.days,
      m.stats.seven,
      m.stats.median ?? "",
      m.stats.common,
      m.stats.wins,
    ]);
  saveCsv(rows, "analysis-" + r.to + ".csv");
}

const remoteHttp =
  location.protocol === "http:" &&
  !["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);
const secretNote =
  "<small>网页录入的凭据以明文保存在数据库及备份中，保存后不回显。" +
  (remoteHttp ? "当前 HTTP 连接未加密。" : "") +
  "</small>";
async function sourcePreferences() {
  const s = await api("preferences");
  const keyStatus = s.webKey
    ? "已使用网页密钥"
    : s.configured
      ? "已使用文件密钥"
      : "尚未配置密钥";
  form(
    "SteamDT 采集设置",
    "<p>" +
      keyStatus +
      " · 留空保留当前密钥</p>" +
      input(
        "新密钥",
        "key",
        "",
        "password",
        'maxlength="512" autocomplete="new-password"',
      ) +
      secretNote +
      '<label class="check"><input name="automatic" type="checkbox"' +
      (s.automatic ? " checked" : "") +
      ">开启自动采集</label>" +
      input(
        "自动采集周期（分钟）",
        "minutes",
        s.minutes,
        "number",
        'required min="1" max="1440"',
      ) +
      input(
        "最小请求间隔（秒）",
        "floor",
        s.floor,
        "number",
        'required min="60" max="86400"',
      ) +
      "<small>实际周期取两者中的较长时间。接口限流期间仍需等待。</small>" +
      "<h3>单件买入手续费</h3><small>普通买入默认额外费用为 0 分，不计卖家、充值和提现费用。如有支付渠道加价，请填单件实际费用。留空不参与折扣计算。</small>" +
      ["BUFF", "悠悠有品", "C5"]
        .map((label, i) =>
          input(
            label + "（分）",
            "fee" + i,
            s.fees[i] ?? "",
            "number",
            'min="0" max="100000"',
          ),
        )
        .join("") +
      '<label class="check"><input name="verified" type="checkbox"' +
      (s.verified ? " checked" : "") +
      ">已核实人民币买价和买费（自定义非零买费时勾选）</label>" +
      '<button type="button" id="resetSource">恢复文件和环境变量设置</button>',
    "保存采集设置",
    (v) =>
      api(
        "preferences",
        {
          key: v.key.trim(),
          automatic: !!v.automatic,
          minutes: +v.minutes,
          floor: +v.floor,
          fees: [v.fee0, v.fee1, v.fee2].map((x) => (x === "" ? null : +x)),
          verified: !!v.verified,
        },
        "PUT",
      ),
  );
  $("resetSource").onclick = async () => {
    if (!confirm("清除网页密钥、采集周期和手续费设置，恢复部署配置？")) return;
    try {
      await api("preferences", { reset: true }, "PUT");
      $("modal").close();
      await refresh();
      message("已恢复部署配置");
    } catch (e) {
      message(e.message);
    }
  };
}
const channelFields = {
  bark: [["url", "完整 Bark HTTPS 地址", "password"]],
  webhook: [["url", "Webhook HTTPS 地址", "password"]],
  telegram: [
    ["token", "机器人令牌", "password"],
    ["chat_id", "会话 ID", "number"],
  ],
  smtp: [
    ["host", "SMTP 主机"],
    ["port", "TLS 端口", "number", 465],
    ["username", "用户名"],
    ["password", "密码或授权码", "password"],
    ["from", "发件邮箱", "email"],
    ["to", "收件邮箱", "email"],
  ],
  onebot: [
    ["url", "服务地址（内网 IP 可用 HTTP）", "url"],
    ["token", "访问令牌（可选）", "password"],
    ["target", "用户或群号", "number"],
  ],
};
async function manageChannels() {
  const { channels } = await api("preferences");
  show(
    "管理通知渠道",
    "<p>网页渠道可在这里替换或删除。文件渠道仍在部署目录管理。</p>" +
      channels
        .map((c, i) =>
          row(
            esc(c.id) + " · " + esc(c.kind),
            '<div class="actions"><button data-edit="' +
              i +
              '">替换</button><button data-remove="' +
              i +
              '">删除</button></div>',
          ),
        )
        .join("") +
      '<div class="actions"><button class="primary" id="newChannel">添加渠道</button>' +
      btn("测试与订阅", "notifications") +
      "</div>",
  );
  $("newChannel").onclick = () => channelForm();
  for (const b of $("body").querySelectorAll("[data-edit]"))
    b.onclick = () => channelForm(channels[b.dataset.edit]);
  for (const b of $("body").querySelectorAll("[data-remove]"))
    b.onclick = async () => {
      const { id } = channels[b.dataset.remove];
      if (!confirm("删除渠道 " + id + " 并取消其等待中的通知？")) return;
      try {
        await api("preferences/channel", { id, remove: true }, "PUT");
        await manageChannels();
      } catch (e) {
        message(e.message);
      }
    };
}
function channelForm(old) {
  form(
    old ? "替换通知渠道" : "添加通知渠道",
    input(
      "渠道编号（字母、数字、短横线或下划线）",
      "id",
      old?.id || "",
      "text",
      'required maxlength="48"' + (old ? " readonly" : ""),
    ) +
      select(
        "渠道类型",
        "kind",
        Object.keys(channelFields)
          .map((k) =>
            option(
              k,
              {
                bark: "Bark",
                webhook: "Webhook",
                telegram: "Telegram",
                smtp: "邮件",
                onebot: "OneBot",
              }[k],
            ),
          )
          .join(""),
      ) +
      '<div id="channelParams" class="form"></div>' +
      secretNote +
      "<small>保存后到「通知与渠道」测试并确认收件，再启用订阅。更换凭据会取消旧任务并重置验证。</small>",
    "保存渠道",
    (v) => {
      const { id, kind, target_type, ...data } = v;
      for (const [k, , type] of channelFields[kind]) {
        if (type === "number") {
          data[k] = Number(data[k]);
          if (!Number.isSafeInteger(data[k])) throw Error("请输入有效整数");
        }
        if (data[k] === "") delete data[k];
      }
      return api(
        "preferences/channel",
        { id, kind, target_type, data, replace: !!old },
        "PUT",
      );
    },
  );
  const kind = $("entry").elements.kind;
  kind.value = old?.kind || "bark";
  kind.onchange = () => {
    $("channelParams").innerHTML =
      channelFields[kind.value]
        .map(([k, label, type = "text", value = ""]) =>
          input(
            label,
            k,
            value,
            type,
            'autocomplete="new-password" ' +
              (kind.value === "onebot" && k === "token" ? "" : "required"),
          ),
        )
        .join("") +
      (kind.value === "onebot"
        ? select(
            "接收目标",
            "target_type",
            option("users", "个人") + option("groups", "群组"),
          )
        : "");
  };
  kind.onchange();
}

function welcome(step, settings) {
  $("app").hidden = true;
  $("login").hidden = true;
  $("welcome").hidden = false;
  $("welcomeError").textContent = "";
  const form = $("welcomeForm");
  const index = ["admin", "source", "channels"].indexOf(step);
  $("welcome")
    .querySelectorAll("li")
    .forEach((li, i) => {
      li.classList.toggle("completed", i < index);
      if (i === index) li.setAttribute("aria-current", "step");
      else li.removeAttribute("aria-current");
    });
  $("welcomeTitle").textContent = [
    "创建管理员密码",
    "设置 SteamDT 行情采集",
    "通知渠道（可选）",
  ][index];
  const submit = (label) =>
    '<button class="primary" type="submit">' + label + "</button>";
  if (step === "admin") {
    const attrs =
      'required minlength="12" maxlength="256" autocomplete="new-password"';
    form.innerHTML =
      "<p>首次使用，请为面板设置至少 12 个字符的登录密码。</p>" +
      (remoteHttp
        ? '<small class="warn">当前 HTTP 连接未加密，请确认处于可信内网。</small>'
        : "") +
      input("管理员密码", "password", "", "password", attrs) +
      input("再次输入密码", "confirm", "", "password", attrs) +
      submit("创建并继续");
  } else if (step === "source") {
    form.innerHTML =
      "<p>通过 SteamDT 获取最新报价。没有密钥也可以先导入 CSV，稍后在「更多 → 采集设置」中接入。</p>" +
      input(
        settings.configured ? "已配置密钥，留空保留原值" : "SteamDT API 密钥",
        "key",
        "",
        "password",
        'maxlength="512" autocomplete="new-password"',
      ) +
      secretNote +
      '<label class="check"><input name="automatic" type="checkbox"' +
      (settings.automatic ? " checked" : "") +
      ">开启自动采集</label>" +
      input(
        "采集周期（分钟）",
        "minutes",
        settings.minutes,
        "number",
        'required min="1" max="1440"',
      ) +
      "<small>请按接口额度选择频率。两次请求至少间隔 " +
      settings.floor +
      " 秒。</small>" +
      submit("保存并继续") +
      (settings.configured
        ? ""
        : '<button type="submit" name="csv" formnovalidate>暂不接入，先用 CSV</button>');
  } else {
    const count = settings.channels.length;
    form.innerHTML =
      "<p>站内提醒已开启。你也可以通过 Bark、Telegram、邮件、Webhook 或 OneBot 接收通知。</p>" +
      (count
        ? "<strong>已添加 " +
          count +
          " 个网页渠道</strong><small>进入面板后，前往「更多 → 通知与渠道」发送测试，确认收件并开启订阅。</small>"
        : "<small>稍后可在「更多 → 管理通知渠道」中添加。</small>") +
      '<button type="button" id="addWelcomeChannel">' +
      (count ? "继续添加渠道" : "添加通知渠道") +
      "</button>" +
      submit(count ? "完成设置，进入面板" : "跳过，进入面板");
    $("addWelcomeChannel").onclick = () => channelForm();
  }
  $("welcomeTitle").focus();
  form.onsubmit = async (e) => {
    e.preventDefault();
    const button = e.submitter;
    const v = Object.fromEntries(new FormData(form));
    $("welcomeError").textContent = "";
    const buttons = form.querySelectorAll("button");
    buttons.forEach((b) => (b.disabled = true));
    try {
      if (step === "admin") {
        if (v.password !== v.confirm) throw Error("两次密码不一致，请重新输入");
        await api("setup", { password: v.password });
        form.reset();
      } else if (step === "source") {
        const skip = button?.name === "csv";
        if (skip && v.key.trim() && !confirm("放弃刚输入的密钥并跳过采集？"))
          return;
        await api(
          "preferences",
          {
            onboarding: true,
            key: skip ? "" : v.key.trim(),
            automatic: !skip && !!v.automatic,
            minutes: skip ? settings.minutes : +v.minutes,
          },
          "PUT",
        );
      } else await api("onboarding/finish", {});
      await refresh();
      if (!data) message("请使用刚设置的密码登录");
    } catch (err) {
      $("welcomeError").textContent = err.message;
    } finally {
      buttons.forEach((b) => (b.disabled = false));
    }
  };
}

async function boot() {
  try {
    const callback = new URLSearchParams(location.search);
    if (callback.has("steam_state")) history.replaceState(null, "", "/");
    const { lan, setup } = await api("access");
    if (remoteHttp) {
      const warning = $("accessWarning");
      warning.hidden = false;
      warning.textContent = "HTTP 不加密，仅在可信内网输入密码。";
      if (!lan) {
        $("login").hidden = false;
        $("password").disabled = true;
        $("login").querySelector("button").disabled = true;
        warning.textContent =
          "当前未开启内网 HTTP。请改用 HTTPS，或在服务端设置 LAN_HTTP=1 后重启。";
        return;
      }
    }
    if (setup) welcome("admin");
    else {
      await refresh();
      if (callback.has("steam_state") && data) {
        go("stock");
        try {
          data.steamId = await api(
            "steam/verify",
            Object.fromEntries(callback),
          );
          await syncInventory();
        } catch (e) {
          message(e.message);
        }
      }
    }
  } catch (e) {
    $("login").hidden = false;
    message("无法读取初始化状态，请刷新重试。" + e.message);
  }
}
boot();
