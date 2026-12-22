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
let modalBackFn = null,
  sourceTab = "overview",
  sourceFilter = "",
  sourceNetworkCache = null,
  sourceNetworkTest = null;
function message(s, isError = false) {
  if ($("modal").open && isError) {
    const err = $("error");
    err.textContent = s;
    err.hidden = !s;
    return;
  }
  clearTimeout(toast);
  $("message").textContent = s;
  $("message").classList.toggle("is-error", !!isError);
  $("message").hidden = false;
  toast = setTimeout(() => ($("message").hidden = true), isError ? 5200 : 4000);
}
function clearModalError() {
  const err = $("error");
  err.textContent = "";
  err.hidden = true;
}
function show(title, html, opts = {}) {
  const modal = $("modal");
  modal.dataset.size = opts.size || "md";
  $("caption").textContent = title;
  const sub = $("modalSub");
  if (opts.sub) {
    sub.textContent = opts.sub;
    sub.hidden = false;
  } else {
    sub.textContent = "";
    sub.hidden = true;
  }
  modalBackFn = typeof opts.onBack === "function" ? opts.onBack : null;
  $("modalBack").hidden = !modalBackFn;
  $("body").innerHTML = html;
  $("body").scrollTop = 0;
  clearModalError();
  if (!modal.open) modal.showModal();
}
function askConfirm(text, opts = {}) {
  return new Promise((resolve) => {
    const dlg = $("confirmModal");
    $("confirmTitle").textContent = opts.title || "确认操作";
    $("confirmText").textContent = text;
    const okBtn = $("confirmOk");
    okBtn.textContent = opts.confirmText || "确认";
    okBtn.className = opts.danger ? "danger" : "primary";
    $("confirmCancel").textContent = opts.cancelText || "取消";
    let settled = false;
    const finish = (val) => {
      if (settled) return;
      settled = true;
      dlg.onclose = null;
      okBtn.onclick = null;
      $("confirmCancel").onclick = null;
      if (dlg.open) dlg.close();
      resolve(val);
    };
    okBtn.onclick = () => finish(true);
    $("confirmCancel").onclick = () => finish(false);
    dlg.onclose = () => finish(false);
    dlg.showModal();
  });
}
function loggedOut() {
  steamStock = null;
  sourceNetworkCache = null;
  sourceNetworkTest = null;
  clearTrend();
  generation++;
  $("drawer").close();
  if ($("confirmModal").open) $("confirmModal").close();
  $("body").replaceChildren();
  clearModalError();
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
  const res = await fetch("/api/" + path, {
    method,
    signal,
    headers: {
      "Content-Type": "application/json",
      "X-CSRF-Token": data?.csrf || "",
      ...(path === "setup" ? { "X-Radar-Setup": "1" } : {}),
    },
    body: body == null ? undefined : JSON.stringify(body),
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
    await api("login", {
      password: $("password").value,
      remember: $("remember").checked,
    });
    $("password").value = "";
    await refresh();
    if (!data) message("未能建立会话，请检查浏览器 Cookie 和 HTTP 访问设置", true);
  } catch (e) {
    message(e.message, true);
  }
};
$("refresh").onclick = refresh;
$("sourceQuick").onclick = () => showSource();
$("close").onclick = () => $("modal").close();
$("modalBack").onclick = () => {
  if (modalBackFn) modalBackFn();
};
$("modal").addEventListener("click", (e) => {
  if (e.target === $("modal")) $("modal").close();
});
$("confirmModal").addEventListener("click", (e) => {
  if (e.target === $("confirmModal")) $("confirmModal").close();
});
$("filters").onclick = () => {
  $("drawerBody").append($("filterbar"));
  $("drawer").showModal();
};
$("drawerClose").onclick = () => $("drawer").close();
$("done").onclick = () => $("drawer").close();
$("drawer").addEventListener("click", (e) => {
  if (e.target === $("drawer")) $("drawer").close();
});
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
  const fc = b.forecastRatio ? "（7日预测 " + esc(b.forecastRatio) + " 折）" : "";
  const qty = a.snapshot.sizing?.qty ? " · 凑额约 " + a.snapshot.sizing.qty + " 件" : "";
  const label = esc(b.platform) + " · " + esc(b.ratio) + " 折" + fc;
  const expired = a.active === false || b.expires < current();
  const targetUrl =
    b.url || item(a.item)?.links?.[b.platform] || hangknifeItemUrl(a.name);
  return row(
    "<b>" +
      esc(a.name) +
      "</b> · " +
      label +
      "<small>" +
      local(a.at) +
      " · 买入 " +
      money(b.cost) +
      " · 预计净到 " +
      money(b.net) +
      qty +
      (expired ? " · 报价已过期" : "") +
      (a.read ? " · 已读" : "") +
      "</small>",
    (targetUrl ? link("去 " + esc(b.platform) + " 核价", targetUrl) : "") +
      (a.read ? "" : " " + btn("已读", "readAlert", a.id, "btn-sm")),
  );
}
let lastDeal = 0;
function showDeals(src) {
  const deals = src.alerts.filter((a) => a.snapshot.source === "steam-direct");
  const unreadActive = deals.filter((a) => !a.read && (a.active ?? a.snapshot.best.expires >= current()));
  const history = deals.filter((a) => !unreadActive.includes(a));
  const box = $("dealNotice");
  box.hidden = !deals.length;
  if (!deals.length) return;
  const latest = unreadActive[0];
  if (latest) {
    const newDeal = lastDeal !== latest.id;
    if (newDeal && current() - latest.at < 120) {
      message(
        "折扣达标 · " +
          latest.name +
          " · " +
          latest.snapshot.best.platform +
          " " +
          latest.snapshot.best.ratio +
          " 折" +
          (latest.snapshot.best.forecastRatio ? "（预测 " + latest.snapshot.best.forecastRatio + " 折）" : ""),
      );
    }
    lastDeal = latest.id;
  }
  const open = box.querySelector("details")?.open;
  if (unreadActive.length) {
    box.innerHTML =
      '<div class="row deal-head"><b class="good">当前有效提醒（' +
      unreadActive.length +
      ' 条）</b>' +
      btn("全部已读", "readAllAlerts", "", "btn-sm") +
      "</div>" +
      unreadActive.slice(0, 5).map(dealLine).join("") +
      (history.length
        ? "<details" +
          (open ? " open" : "") +
          "><summary>已读 / 过期提醒（" +
          history.length +
          " 条）</summary>" +
          history.slice(0, 20).map(dealLine).join("") +
          "</details>"
        : "");
  } else {
    box.innerHTML =
      '<div class="row deal-head"><small>暂无未读有效提醒</small>' +
      btn("全部已读", "readAllAlerts", "", "btn-sm") +
      "</div>" +
      "<details" +
      (open ? " open" : "") +
      "><summary>查看历史提醒（" +
      history.length +
      " 条）</summary>" +
      history.slice(0, 20).map(dealLine).join("") +
      "</details>";
  }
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
  const unreadAlerts = src.alerts.filter((a) => !a.read && (a.active ?? true)).length;
  if (unreadAlerts)
    $("stamp").textContent += " · 未读提醒 " + unreadAlerts + " 条";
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
  const hk = data.market?.hangknife;
  const active = data.items.filter(
    (i) => i.enabled && data.source.active.includes(i.name),
  );
  const count = active.filter((i) => i.direct?.cny).length;
  $("steamProgress").textContent =
    "有效 Steam 求购 " +
    count +
    " / " +
    active.length +
    (hk?.count
      ? " · 挂刀网辅助 " + (hk.withSteamBid ?? hk.count) + " / " + hk.count
      : "") +
    (fx?.micros && current() - fx.at < 900
      ? " · 1 美元 ≈ " +
        (fx.micros / 1000000).toFixed(4) +
        " 元" +
        (fx.jpyMicros ? " · 100 日元 ≈ " + (fx.jpyMicros / 10000).toFixed(4) + " 元" : "") +
        "（" +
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
      (!$("eligibleOnly")?.checked || i.sizing?.eligible) &&
      (!platform ||
        [...i.quotes, ...observations(i)].some((x) => x.platform === platform)),
  );
  const rankMode = $("ranking").value;
  if (rankMode === "volume")
    rows.sort((a, b) => (b.i.volume ?? -1) - (a.i.volume ?? -1));
  else if (rankMode === "forecast")
    rows.sort((a, b) => {
      const av = a.b?.forecastRatioBp ?? a.b?.ratioBp ?? 999999;
      const bv = b.b?.forecastRatioBp ?? b.b?.ratioBp ?? 999999;
      return av - bv;
    });
  else if (rankMode === "price")
    rows.sort((a, b) => (b.b?.cost ?? -1) - (a.b?.cost ?? -1));
  page = Math.min(page, Math.max(0, Math.ceil(rows.length / 50) - 1));
  $("quotes").innerHTML =
    rows
      .slice(page * 50, page * 50 + 50)
      .map(({ i, b }) => {
        const s = i.quotes.find((x) => x.platform === "STEAM");
        const obs = observations(i);
        const d = i.direct;
        const bid = d ? d.cny : s?.bid;
        const net = d ? d.net : (i.net ?? s?.net);
        const price = (p) => {
          const quote = i.quotes.find((x) => x.platform === p);
          const raw = obs.find((x) => x.platform === p);
          const choice = i.choices.find(
            (x) => x.platform === p && x.expires >= current(),
          );
          const hkKey = p === "BUFF" ? "buffAsk" : p === "UU" ? "uuAsk" : "c5Ask";
          const hkAsk = i.hangknife?.[hkKey] ?? null;
          const hkAt = hkAsk != null ? i.hangknife?.updatedAt : null;
          const at = choice?.at ?? quote?.at ?? raw?.at ?? hkAt;
          const ask =
            choice?.ask ??
            quote?.ask ??
            (raw?.ask ? Math.round(Number(raw.ask) * 100) : null) ??
            hkAsk;
          const best = b?.platform === p;
          const targetFold = i.target / 1000;
          let subHtml = "";
          if (choice) {
            const ratioNum = Number(choice.ratio);
            const cls = choice.hit
              ? "disc-hit"
              : ratioNum <= targetFold + 0.5
                ? "disc-near"
                : "disc-muted";
            const refTag =
              choice.buySource === "hangknife" || choice.steamSource === "hangknife"
                ? choice.stale
                  ? " · 挂刀网参考"
                  : " · 挂刀网"
                : choice.steamSource === "steam-stale"
                  ? " · 缓存"
                  : "";
            subHtml =
              '<span class="disc-tag ' +
              cls +
              '">' +
              (choice.hit ? "✓ " : "") +
              choice.ratio +
              " 折" +
              refTag +
              "</span>";
          } else if (!ask) {
            subHtml = '<span class="disc-tag disc-muted">暂无报价</span>';
          } else if (!at || current() - at > 1800) {
            subHtml =
              '<span class="disc-tag disc-stale">' +
              (hkAsk != null ? "挂刀网 · " : "") +
              esc(ageLabel({ at })) +
              "</span>";
          } else if (d && Math.abs(d.at - at) > 900) {
            subHtml =
              '<span class="disc-tag disc-stale">不同步 · ' +
              ageLabel({ at }) +
              "</span>";
          } else if (quote && quote.fee == null) {
            subHtml = '<span class="disc-tag disc-stale">买费未设置</span>';
          } else {
            subHtml =
              '<span class="disc-tag disc-muted">' + ageLabel({ at }) + "</span>";
          }
          return (
            '<div class="price-cell' +
            (best ? " is-best" : "") +
            '"><div class="price-head">' +
            (i.links?.[p] ? link(p, i.links[p]) : '<span class="plat-name">' + p + "</span>") +
            (best ? '<span class="best-badge">最低</span>' : "") +
            '</div><div class="price-val">' +
            money(
              choice?.cost ?? (ask == null ? null : ask + (quote?.fee ?? 0)),
            ) +
            "</div>" +
            subHtml +
            "</div>"
          );
        };
        const cat = categories[i.category] ? i.category : "case";
        const sz = i.sizing;
        const fc = i.forecast;
        const targetYuan = ((sz?.walletTargetFen ?? data.strategy?.wallet_target_fen ?? 10000) / 100).toFixed(0);
        const fcPill = b?.forecastRatio
          ? '<span class="fc-tag" title="7日保守净得 ' +
            esc(money(fc?.net)) +
            " · " +
            esc(fc?.label || "") +
            (fc?.spreadPct != null ? " · IQR波动 " + fc.spreadPct + "%" : "") +
            '">预测 ' +
            esc(b.forecastRatio) +
            " 折</span>"
          : "";
        const qtyPill = sz?.qty
          ? '<span class="meta-text">凑¥' +
            targetYuan +
            "约 " +
            sz.qty +
            " 件</span>"
          : "";
        const eligPill = sz?.reasons?.length
          ? '<span class="elig-pill" title="' +
            esc(sz.reasons.join("；")) +
            '">' +
            esc(sz.reasons[0]) +
            "</span>"
          : "";
        const sellDepth = b?.sellCount != null
          ? " · " + esc(b.platform) + "在售 " + b.sellCount.toLocaleString("zh-CN")
          : "";
        return (
          '<div class="entry" data-cat="' +
          esc(cat) +
          '"' +
          (sz?.reasons?.length ? ' data-ineligible="1"' : "") +
          '><div class="item-cell"><b class="item-title">' +
          name(i.id) +
          '</b><div class="item-meta"><span class="cat-badge cat-' +
          esc(cat) +
          '">' +
          categories[cat] +
          '</span><span class="meta-text">目标 ' +
          (i.target / 1000).toFixed(2) +
          " 折</span>" +
          fcPill +
          qtyPill +
          eligPill +
          '</div><small class="item-vol" title="' +
          esc(local(i.volumeAt)) +
          '">Steam 24h 成交 ' +
          (i.volume == null ? "—" : i.volume.toLocaleString("zh-CN") + " 件") +
          sellDepth +
          "</small></div>" +
          price("BUFF") +
          price("UU") +
          price("C5") +
          '<div class="steam-cell"><small>Steam 求购 / 净到</small><div class="steam-val">' +
          (d && d.bid == null
            ? "暂无买单"
            : bid != null || net != null
              ? money(bid) + " / " + money(net)
              : i.lastValid?.bid != null
                ? money(i.lastValid.bid) + " / " + money(i.lastValid.net)
                : "— / —") +
          '</div><small class="' +
          (d?.currency === "CNY" && !d?.stale ? "good" : d?.stale ? "warn" : "") +
          '">' +
          (d
            ? (d.source === "hangknife"
                ? d.stale
                  ? "挂刀网参考"
                  : "● 挂刀网补全"
                : d.source === "steam-stale"
                  ? "Steam 缓存"
                  : d.currency === "CNY"
                    ? "● 国区直查"
                    : d.cny
                      ? "折算估值"
                      : "无法折算") +
              " · " +
              (d.at ? local(d.at).slice(11) : "—")
            : i.lastValid?.at
              ? "上次有效 · " + local(i.lastValid.at).slice(5, 16)
              : s
                ? esc(i.source)
                : "等待自动更新") +
          "</small></div>" +
          btn("核价", "detail", i.id, "btn-sm") +
          "</div>"
        );
      })
      .join("") ||
    '<div class="empty">' +
      (data.items.length
        ? "暂无符合条件的商品"
        : "请先在「更多 → 观察池」添加商品") +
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
for (const k of ["search", "hit", "eligibleOnly", "category", "platform", "ranking"])
  if ($(k))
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
    "</p></div>";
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
    '</div><p>Steam 加速：' +
    esc(data.market?.network?.modeLabel || "Watt 模式（内置反代隧道 + TLS 分片）") +
    (data.market?.network?.proxyConfigured
      ? "（当前已通过代理 " + esc(data.market.network.proxyKind) + " 连接）"
      : "") +
    '</p><div class="actions">' +
    btn("行情源与加速", "source", "", "primary") +
    btn("采集设置", "preferences") +
    btn("管理通知渠道", "manageChannels") +
    btn("补录 Steam 净额", "fee") +
    btn("策略与提醒", "strategySettings") +
    btn("通知与渠道", "notifications") +
    "</div><h2>观察池</h2>" +
    '<div class="actions">' +
    btn("添加商品", "addWatch") +
    btn("批量导入候选", "bulkWatch") +
    "</div>" +
    '<input type="search" id="watchSearch" placeholder="搜索商品名或品类" aria-label="搜索观察池"><div id="watches">' +
    data.items
      .map((i) => {
        const cat = categories[i.category] ? i.category : "case";
        return row(
          '<span class="cat-badge cat-' +
            esc(cat) +
            '">' +
            categories[cat] +
            "</span> " +
            name(i.id) +
            "<small>" +
            (i.enabled
              ? (i.adaptive ? "自动 · " : "") + frequencies[i.mode]
              : "已暂停") +
            " · " +
            (i.target / 1000).toFixed(2) +
            " 折</small>",
          btn("设置", "watch", i.id),
        );
      })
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
function form(title, fields, submit, save, opts = {}) {
  show(
    title,
    '<form id="entry" class="form">' +
      fields +
      '<div class="modal-foot inline-foot">' +
      '<button type="button" id="entryCancel">' +
      (opts.onBack ? "返回" : "取消") +
      "</button>" +
      '<button type="submit" class="' +
      (opts.submitClass || "primary") +
      '">' +
      submit +
      "</button></div></form>",
    opts,
  );
  const f = $("entry");
  $("entryCancel").onclick = () => {
    if (opts.onBack) opts.onBack();
    else $("modal").close();
  };
  f.onsubmit = async (e) => {
    e.preventDefault();
    const button = e.submitter || f.querySelector('button[type="submit"]');
    if (button.disabled) return;
    button.disabled = true;
    clearModalError();
    try {
      const result = await save(Object.fromEntries(new FormData(f)));
      if (result === false) return;
      await refresh();
      if (opts.onSuccess) {
        opts.onSuccess(result);
      } else if (opts.onBack) {
        opts.onBack();
      } else {
        $("modal").close();
      }
      message(opts.successText || "已保存");
    } catch (e) {
      message(e.message, true);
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
  if (!data.items.length) return message("请先在观察池添加商品", true);
  const key = operationId();
  form(
    signal ? "登记买入 · 信号 #" + signal.id : "登记买入",
    '<div class="form-grid">' +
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
      input("可售时间 · 可留空", "available", "", "datetime-local", "") +
      "</div>",
    "确认买入",
    async (v) => {
      if (
        !(await askConfirm(
          item(v.item).name +
            " · 买入 " +
            v.qty +
            " 件，总成本 " +
            money(fen(v.cost)) +
            "，剩余 " +
            v.qty +
            " 件",
          { title: "确认登记买入", confirmText: "确认写入" },
        ))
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
    async (v) => {
      const qty = s?.qty || +v.qty;
      const remaining =
        l.left -
        (["paid", "pending"].includes(v.state) && s?.state !== "pending"
          ? qty
          : 0);
      if (
        !(await askConfirm(
          states[v.state] +
            " " +
            qty +
            " 件 · 批次成本 " +
            money(l.cost) +
            " · 未售剩余 " +
            remaining +
            " 件" +
            (v.net ? " · 净到 " + money(fen(v.net)) : ""),
          { title: "确认销售记录", confirmText: "保存记录" },
        ))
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
      link("挂刀网直达", hangknifeItemUrl(i.name)) +
      link("Steam 市场", steamMarketUrl(i.name)) +
      btn("复制名称", "copy", i.id) +
      btn("查看趋势", "chart") +
      Object.entries(i.links || {})
        .filter(([p]) => ["BUFF", "UU", "C5"].includes(p))
        .map(([p, url]) => link("去 " + esc(p) + " 购买", url))
        .join(" ") +
      '</div><section id="autoCheckBox" class="sub-panel"><div class="empty">正在自动请求最新核价…</div></section>' +
      (i.direct?.net
        ? '<div class="kpi-grid kpi-compact">' +
          '<article class="kpi-card"><small>Steam 最高求购</small><strong>' +
          (masked
            ? "••••"
            : esc(i.direct.currency) + " " + (i.direct.bid / 100).toFixed(2)) +
          "</strong><small>" +
          (i.direct.source === "hangknife"
            ? i.direct.stale
              ? "挂刀网参考（较旧）"
              : "挂刀网补全"
            : i.direct.source === "steam-stale"
              ? "Steam 缓存"
              : i.direct.currency === "CNY"
                ? "国区直出"
                : "折合 " + money(i.direct.cny)) +
          "</small></article>" +
          '<article class="kpi-card"><small>预计扣费</small><strong>' +
          money(i.direct.cny - i.direct.net) +
          "</strong><small>Steam 5% + CS2 10%</small></article>" +
          '<article class="kpi-card"><small>预计净到</small><strong>' +
          money(i.direct.net) +
          "</strong><small>" +
          local(i.direct.at) +
          "</small></article>" +
          '<article class="kpi-card"><small>目标含费上限</small><strong>' +
          money(i.ceiling) +
          "</strong><small>目标 " +
          (i.target / 1000).toFixed(2) +
          " 折</small></article></div>"
        : "") +
      (i.forecast?.net
        ? '<section class="sub-panel"><h3>7 天预测与额度估算</h3><div class="kpi-grid kpi-compact">' +
          '<article class="kpi-card"><small>保守预测净得 (P25)</small><strong>' +
          money(i.forecast.net) +
          "</strong><small>" +
          esc(i.forecast.label) +
          " · " +
          i.forecast.days +
          " 天 / " +
          i.forecast.buckets +
          " 桶</small></article>" +
          '<article class="kpi-card"><small>常态中位净得 (P50)</small><strong>' +
          money(i.forecast.p50) +
          "</strong><small>区间 " +
          money(i.forecast.min) +
          " ~ " +
          money(i.forecast.max) +
          "</small></article>" +
          '<article class="kpi-card"><small>历史波动</small><strong>IQR ' +
          i.forecast.spreadPct +
          "%</strong><small>全幅 " +
          i.forecast.rangePct +
          "%</small></article>" +
          '<article class="kpi-card"><small>凑额估算</small><strong>' +
          (i.sizing?.qty ? i.sizing.qty + " 件" : "—") +
          "</strong><small>目标 ¥" +
          ((i.sizing?.walletTargetFen ?? 10000) / 100).toFixed(0) +
          (i.sizing?.reasons?.length ? " · " + esc(i.sizing.reasons[0]) : " · 满足策略") +
          "</small></article></div></section>"
        : "") +
      (i.quotes.length
        ? '<section class="sub-panel"><h3>平台核价</h3><div class="table-wrap"><table class="data-table"><thead><tr><th>平台</th><th>在售</th><th>求购 / 买费</th><th>更新时间</th></tr></thead><tbody>' +
          i.quotes
            .map(
              (q) =>
                "<tr><td><b>" +
                esc(q.platform) +
                "</b></td><td>" +
                money(q.ask) +
                "</td><td>" +
                (q.platform === "STEAM"
                  ? "求购 " + money(q.bid)
                  : "买费 " + money(q.fee)) +
                "</td><td>" +
                local(q.at) +
                (current() - q.at > 1800 ? ' <span class="pill pill-warn">过期</span>' : "") +
                "</td></tr>",
            )
            .join("") +
          "</tbody></table></div></section>"
        : "") +
      (i.choices.filter((b) => b.expires >= current()).length
        ? '<section class="sub-panel"><h3>压力测试</h3>' +
          i.choices
            .filter((b) => b.expires >= current())
            .map((b) =>
              row(
                "<b>" + esc(b.platform) + "</b> · " + b.ratio + " 折",
                "<small>净额降 5% → " +
                  b.down5 +
                  " 折 · 降 10% → " +
                  b.down10 +
                  " 折</small>",
              ),
            )
            .join("") +
          "</section>"
        : "") +
      (i.reason || i.wide
        ? '<p class="warn">' +
          esc(i.reason || "") +
          (i.wide ? " · 价差较大" : "") +
          "</p>"
        : "") +
      (!s?.net
        ? '<div class="actions">' + btn("补录 Steam 净额", "fee", i.id) + "</div>"
        : ""),
    {
      size: "lg",
      sub:
        categories[i.category] +
        " · 目标 " +
        (i.target / 1000).toFixed(2) +
        " 折" +
        (i.checked ? " · 核费于 " + local(i.checked) : ""),
    },
  );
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
      case "sourceSamples":
        showSource("samples");
        break;
      case "sourceNetwork":
        showSource("network");
        break;
      case "poll":
        b.disabled = true;
        b.textContent = "采集中…";
        try {
          const result = await api("sources/poll", {});
          await refresh();
          if (data) {
            showSource(sourceTab);
            message(result.result);
          }
        } catch (err) {
          b.disabled = false;
          b.textContent = "立即采集";
          throw err;
        }
        break;
      case "preferences":
        await sourcePreferences(
          $("modal").open && $("caption").textContent.includes("行情源")
            ? () => showSource(sourceTab)
            : null,
        );
        break;
      case "manageChannels":
        await manageChannels();
        break;
      case "fee":
        fee(i?.quotes.find((q) => q.platform === "STEAM")?.bid);
        break;
      case "hangknifeSync":
        b.disabled = true;
        b.textContent = "同步中…";
        try {
          const hkRes = await api("sources/hangknife/sync", {});
          await refresh();
          if (data) {
            if ($("modal").open && $("caption").textContent.includes("行情源")) {
              showSource(sourceTab);
            }
            message(
              hkRes.cached
                ? "挂刀网刚同步过（30 秒内缓存）"
                : "挂刀网同步完成：" + (hkRes.withSteamBid ?? 0) + " / " + (hkRes.count ?? 0) + " 件含 Steam 求购",
            );
          }
        } catch (err) {
          b.disabled = false;
          b.textContent = "立即同步挂刀网";
          throw err;
        }
        break;
      case "autoCheck":
        await autoCheck(
          i,
          $("caption").textContent.includes("验证")
            ? () => showValidation()
            : () => showSource("samples"),
        );
        break;
      case "recheck":
        if ($("autoCheckBox")) {
          await fetchAndRenderAutoCheck($("autoCheckBox"), id, version);
        } else {
          await autoCheck(i);
        }
        break;
      case "manualQuote":
        manualQuote(
          i,
          $("caption").textContent.includes("验证")
            ? () => showValidation()
            : () => showSource("samples"),
        );
        break;
      case "validation":
        await showValidation();
        break;
      case "detail":
        detail(i);
        if (observations(i).length) {
          $("body").insertAdjacentHTML("beforeend", observationDetails(i));
        }
        $("body").insertAdjacentHTML(
          "beforeend",
          '<section id="prices" class="sub-panel">读取走势…</section>',
        );
        fetchAndRenderAutoCheck($("autoCheckBox"), i.id, version);
        showSeries($("prices"), i, true, version);
        break;
      case "chart":
        $("modal").close();
        $("trend").scrollIntoView();
        $("days").focus();
        break;
      case "readAlert":
        await api("alerts/read", { ids: [+id] });
        await refresh();
        break;
      case "readAllAlerts":
        await api("alerts/read", { all: true });
        await refresh();
        message("已全部标记为已读");
        break;
      case "strategySettings": {
        const s = data.strategy || {
          wallet_target_fen: 10000,
          min_unit_price_fen: 200,
          min_sell_count: 50,
          min_daily_volume: 300,
          max_qty_for_target: 60,
          alert_cooldown_secs: 21600,
          alert_min_improve_bp: 150,
          alert_confirm_count: 2,
          use_forecast_for_alerts: true,
        };
        form(
          "策略与提醒设置",
          '<div class="form-grid">' +
            input("目标钱包额度（元）", "wallet", (s.wallet_target_fen / 100).toFixed(0), "number", 'required min="10" max="10000" step="1"') +
            input("最低单件买入价（元）", "minPrice", (s.min_unit_price_fen / 100).toFixed(2), "number", 'required min="0" max="10000" step="0.1"') +
            input("最大凑额件数", "maxQty", s.max_qty_for_target, "number", 'required min="1" max="5000" step="1"') +
            input("最低平台在售量", "minSell", s.min_sell_count, "number", 'required min="0" max="1000000" step="1"') +
            input("最低 Steam 24h 成交", "minVol", s.min_daily_volume, "number", 'required min="0" max="1000000" step="1"') +
            input("提醒冷却（小时）", "cooldownH", (s.alert_cooldown_secs / 3600).toFixed(1), "number", 'required min="0.5" max="48" step="0.5"') +
            input("冷却内重报需更低折数", "improveFold", (s.alert_min_improve_bp / 1000).toFixed(2), "number", 'required min="0" max="3" step="0.05"') +
            input("连续达标确认次数", "confirm", s.alert_confirm_count, "number", 'required min="1" max="5" step="1"') +
            '</div><label class="check"><input type="checkbox" name="useForecast"' +
            (s.use_forecast_for_alerts ? " checked" : "") +
            " />提醒同时要求 7 天保守预测折也达标（防求购毛刺误报）</label>",
          "保存策略",
          (v) =>
            api(
              "strategy",
              {
                wallet_target_fen: Math.round(Number(v.wallet) * 100),
                min_unit_price_fen: Math.round(Number(v.minPrice) * 100),
                max_qty_for_target: +v.maxQty,
                min_sell_count: +v.minSell,
                min_daily_volume: +v.minVol,
                alert_cooldown_secs: Math.round(Number(v.cooldownH) * 3600),
                alert_min_improve_bp: Math.round(Number(v.improveFold) * 1000),
                alert_confirm_count: +v.confirm,
                use_forecast_for_alerts: v.useForecast === "on",
              },
              "PUT",
            ),
        );
        break;
      }
      case "bulkWatch":
        form(
          "批量导入商品",
          '<p><small>每行格式：<code>Steam英文全名,品类,频率</code>（品类：case/capsule/package/terminal/skin；频率：auto/daily/fast，后两项可省略）。</small></p>' +
            '<div class="actions">' +
            '<button type="button" class="primary" data-act="enrollCandidates" data-id="">一键补齐 24 件调研候选</button>' +
            '</div><label>自定义清单<textarea name="text" rows="6" placeholder="AK-47 | Slate (Field-Tested),skin,auto\nM4A1-S | Decimator (Field-Tested),skin,auto"></textarea></label>',
          "导入清单",
          async (v) => {
            if (!v.text.trim()) throw new Error("请输入商品清单或点击上方一键补齐");
            const r = await api("watchlist/bulk", { text: v.text, mode: "auto" });
            return r;
          },
          {
            onSuccess: (r) => {
              $("modal").close();
              message(
                "已新增 " +
                  r.added +
                  " 件，跳过 " +
                  r.skipped +
                  " 件" +
                  (r.errors?.length ? "，异常 " + r.errors.length + " 行" : ""),
              );
            },
          },
        );
        break;
      case "enrollCandidates": {
        const r = await api("watchlist/bulk", { preset: "candidates_24", mode: "auto" });
        await refresh();
        $("modal").close();
        message("24 件候选：新增 " + r.added + " 件，已存在 " + r.skipped + " 件");
        break;
      }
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
          show(
            "复制商品名",
            '<p class="muted">浏览器限制自动复制，请全选下方名称后复制：</p><input readonly value="' +
              esc(i.name) +
              '" id="copyFallback">',
            { size: "sm" },
          );
          $("copyFallback")?.select();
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
      case "reviewSignal":
        reviewForm(reviewData.signals.find((s) => s.id === id));
        break;
      case "linkPurchase":
        purchase(reviewData.signals.find((s) => s.id === id));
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
function obsBadge(i, qs) {
  if (i.direct?.source === "hangknife") {
    return [i.direct.stale ? "挂刀网参考" : "挂刀网补全", i.direct.stale ? "pill-warn" : "pill-blue"];
  }
  if (i.direct?.source === "steam-stale") {
    return ["Steam 缓存", "pill-warn"];
  }
  if (i.direct?.net) return ["Steam 直查", "pill-good"];
  if (i.source === "SteamDT" && !i.reason) return ["已核费", "pill-good"];
  const p = problems(qs);
  if (p.includes("过期") || p.includes("异常")) return [p, "pill-warn"];
  return [p, "pill-muted"];
}
function observationDetails(i) {
  const qs = observations(i);
  if (!qs.length) return "";
  const [badgeText, badgeCls] = obsBadge(i, qs);
  const rows = ["BUFF", "UU", "C5", "STEAM"]
    .map((p) => {
      const q = qs.find((x) => x.platform === p);
      if (!q) {
        return (
          "<tr><td><b>" +
          p +
          '</b></td><td colspan="4" class="muted">本轮缺失</td></tr>'
        );
      }
      return (
        "<tr><td><b>" +
        p +
        "</b></td><td>" +
        rawPrice(q.ask) +
        "</td><td>" +
        rawPrice(q.bid) +
        (q.bidState ? ' <small class="inline-note">' + esc(q.bidState) + "</small>" : "") +
        "</td><td>" +
        (q.sellCount ?? "—") +
        " / " +
        (q.biddingCount ?? "—") +
        "</td><td>" +
        ageLabel(q) +
        "<small>" +
        local(q.at) +
        "</small></td></tr>"
      );
    })
    .join("");
  return (
    '<div class="obs-detail">' +
    '<div class="row obs-detail-head">' +
    '<div class="obs-status-wrap"><span class="pill ' +
    badgeCls +
    '">' +
    esc(badgeText) +
    '</span><small>原始数值不代表人民币净到，零价按缺失处理</small></div><div class="actions">' +
    btn("自动核价", "autoCheck", i.id, "primary btn-sm") +
    btn("手工录入", "manualQuote", i.id, "btn-sm") +
    "</div></div>" +
    '<div class="table-wrap"><table class="data-table"><thead><tr><th>平台</th><th>在售</th><th>求购</th><th>在售 / 求购数</th><th>源时间</th></tr></thead><tbody>' +
    rows +
    "</tbody></table></div></div>"
  );
}
function renderSourceOverview(s, d, net) {
  const ratePct = d.runs ? Math.round((d.ok / d.runs) * 100) : 0;
  const syncPct = d.expected ? Math.round((d.fresh / d.expected) * 100) : 0;
  const missingBid = s.health?.missingBid ?? 0;
  const missingAsk = s.health?.missingAsk ?? 0;
  const missingTime = s.health?.missingTime ?? 0;
  const peak = s.health?.peak
    ? (s.health.peak / 1048576).toFixed(1) + " MiB"
    : "—";
  return (
    '<div class="stack">' +
    '<div class="kpi-grid">' +
    '<article class="kpi-card"><small>请求成功率（24h）</small><strong>' +
    d.ok +
    " / " +
    d.runs +
    '</strong><small>' +
    (d.runs ? ratePct + "% · 含手动采集" : "暂无已完成轮次") +
    "</small></article>" +
    '<article class="kpi-card"><small>实盘双侧配对（24h）</small><strong>' +
    (d.combinedTotal
      ? d.combinedPaired.toLocaleString("zh-CN") +
        " / " +
        d.combinedTotal.toLocaleString("zh-CN")
      : "—") +
    "</strong><small>" +
    (d.combinedTotal
      ? Math.round((d.combinedPaired / d.combinedTotal) * 100) +
        "% · 覆盖 " +
        (d.combinedItems ?? 0) +
        " 件（SteamDT + Steam直连）"
      : "等待直连配对采样") +
    "</small></article>" +
    '<article class="kpi-card"><small>SteamDT 单源配对</small><strong>' +
    d.fresh +
    " / " +
    d.expected +
    "</strong><small>" +
    (d.expected && d.fresh === 0
      ? "接口未返回 Steam 求购（实际算折走直连）"
      : d.expected
        ? syncPct + "% · 含核费 " + d.priced + " 条"
        : "等待采样") +
    "</small></article>" +
    '<article class="kpi-card"><small>内存峰值</small><strong>' +
    peak +
    "</strong><small>容器运行期峰值</small></article>" +
    "</div>" +
    (d.ok
      ? '<section class="sub-panel"><div class="row"><h3>24 小时缺失统计</h3><small>成功轮次累计</small></div><div class="stat-pills">' +
        '<span class="pill ' +
        (missingBid ? "pill-warn" : "pill-good") +
        '">Steam 求购缺失 ' +
        missingBid +
        "</span>" +
        '<span class="pill ' +
        (missingAsk ? "pill-warn" : "pill-good") +
        '">买入卖价缺失 ' +
        missingAsk +
        "</span>" +
        '<span class="pill ' +
        (missingTime ? "pill-warn" : "pill-good") +
        '">来源时间缺失 ' +
        missingTime +
        "</span>" +
        "</div></section>"
      : "") +
    '<section class="sub-panel"><div class="row"><div><h3>挂刀网辅助源（hangknife.com）</h3><small>' +
    (() => {
      const hk = data.market?.hangknife || {};
      if (hk.enabled === false) return "已禁用（设置环境变量 HANGKNIFE_ENABLED=1 开启）";
      if (!hk.count) return hk.error ? "同步失败：" + esc(hk.error) : "等待首次自动同步（每 10 分钟）";
      return (
        "已覆盖 " +
        hk.count +
        " 件 · 含 Steam 求购 " +
        (hk.withSteamBid ?? 0) +
        " 件 · 最近同步 " +
        local(hk.lastOk) +
        (hk.latestSteamAt ? " · Steam 源时间 " + local(hk.latestSteamAt) : "") +
        (hk.error ? " · 最近错误：" + esc(hk.error) : "")
      );
    })() +
    "</small></div>" +
    btn("立即同步挂刀网", "hangknifeSync", "", "btn-sm") +
    "</div></section>" +
    '<section class="sub-panel"><div class="row"><div><h3>Steam 加速（Watt 模式）</h3><small>' +
    esc(net?.modeLabel || "Watt 模式（内置反代隧道 + TLS 分片）") +
    (net?.proxyConfigured
      ? " · 当前已通过代理 " + esc(net.proxyKind) + " 连接"
      : net?.activeIp
        ? " · 当前节点 " + esc(net.activeIp)
        : "") +
    "</small></div>" +
    btn("配置与测速", "sourceNetwork", "", "btn-sm") +
    "</div></section>" +
    '<details class="sub-panel collapsible">' +
    '<summary><div class="obs-summary"><b>观察池商品</b><span class="pill pill-blue">' +
    s.active.length +
    " 个采样中</span></div></summary>" +
    (s.active.length
      ? '<div class="chip-grid">' +
        s.active.map((n) => '<span class="chip">' + esc(n) + "</span>").join("") +
        "</div>"
      : '<p class="muted">所有观察商品均已暂停。</p>') +
    "</details></div>"
  );
}
function renderSourceSamples() {
  const items = data.items.filter((i) => observations(i).length);
  if (!items.length) {
    return '<div class="empty">暂无 SteamDT 原始采样数据，请点击右上角「立即采集」或等待下次计划轮次。</div>';
  }
  const rows = items
    .map((i) => {
      const qs = observations(i);
      const [badgeText, badgeCls] = obsBadge(i, qs);
      const b = qs.find((x) => x.platform === "BUFF");
      const u = qs.find((x) => x.platform === "UU");
      const c = qs.find((x) => x.platform === "C5");
      const st = qs.find((x) => x.platform === "STEAM");
      const mini = (lbl, val) =>
        '<span class="mini-price"><small>' + lbl + "</small>" + rawPrice(val) + "</span>";
      return (
        '<details class="obs-item" data-name="' +
        esc(i.name.toLowerCase()) +
        '"><summary><div class="obs-summary">' +
        '<div class="obs-title"><span class="obs-name">' +
        name(i.id) +
        '</span><span class="pill ' +
        badgeCls +
        '">' +
        esc(badgeText) +
        '</span></div>' +
        '<div class="obs-mini-grid">' +
        mini("BUFF", b?.ask) +
        mini("UU", u?.ask) +
        mini("C5", c?.ask) +
        mini("Steam", st?.bid) +
        "</div></div></summary>" +
        '<div class="obs-body">' +
        observationDetails(i) +
        "</div></details>"
      );
    })
    .join("");
  return (
    '<div class="stack">' +
    '<div class="row sample-toolbar">' +
    '<input type="search" id="obsSearch" placeholder="搜索观察商品…" value="' +
    esc(sourceFilter) +
    '" aria-label="筛选原始观察商品">' +
    '<small class="muted">共 ' +
    items.length +
    " 个商品 · 点击条目展开四平台详情</small></div>" +
    '<div id="obsList" class="obs-list">' +
    rows +
    "</div></div>"
  );
}
function renderSourceRuns(s) {
  if (!s.runs.length) {
    return '<div class="empty">暂无采集记录</div>';
  }
  const body = s.runs
    .map((r) => {
      const ok = r.result === "采集成功";
      const cls = ok
        ? "pill-good"
        : r.result.includes("限流")
          ? "pill-warn"
          : "pill-danger";
      return (
        "<tr><td>" +
        local(r.at) +
        '</td><td><span class="pill pill-muted">' +
        (r.manual ? "手动" : "自动") +
        '</span></td><td><span class="pill ' +
        cls +
        '">' +
        esc(r.result) +
        "</span></td><td>" +
        (r.buyHit ?? "—") +
        " / " +
        r.expected +
        "</td><td>" +
        (r.paired ?? 0) +
        " / " +
        r.expected +
        "</td><td>" +
        r.fresh +
        " / " +
        r.priced +
        "</td><td>" +
        r.ms +
        " ms</td></tr>"
      );
    })
    .join("");
  return (
    '<div class="sub-panel"><small class="muted">说明：SteamDT 批量接口不提供 Steam 求购价（bid=0），故单源同步常为 0；实际折扣与提醒使用「SteamDT 卖价 + Steam 直连求购价」实时配对。</small>' +
    '<div class="table-wrap"><table class="data-table">' +
    "<thead><tr><th>时间</th><th>方式</th><th>结果</th><th>国内卖价</th><th>实盘配对</th><th>SteamDT单源/净算</th><th>耗时</th></tr></thead><tbody>" +
    body +
    "</tbody></table></div></div>"
  );
}
function renderSourceAlerts(s) {
  if (!s.alerts.length) {
    return '<div class="empty">暂无低于七折的站内提醒</div>';
  }
  return (
    '<div class="sub-panel">' +
    s.alerts
      .map((a) =>
        a.snapshot.source === "steam-direct"
          ? dealLine(a)
          : row(
              "<b>" + esc(a.name) + "</b><small>" + local(a.at) + "</small>",
              '<span class="pill pill-good">' +
                esc(a.snapshot.best.platform) +
                " · " +
                esc(a.snapshot.best.ratio) +
                " 折</span>",
            ),
      )
      .join("") +
    "</div>"
  );
}
function renderNetworkTestBox(r) {
  if (!r) return "";
  const isCny = r.ok && r.currency === "CNY";
  const badgeCls = isCny ? "pill-good" : r.ok ? "pill-warn" : "pill-danger";
  const badgeLabel = isCny
    ? "连通 · 国区 CNY 直出"
    : r.ok
      ? "连通 · 非国区币种 (" + esc(r.currency) + ")"
      : "连接失败";
  const nodeTable = r.nodes?.length
    ? '<div class="table-wrap"><table class="data-table"><thead><tr><th>Akamai 节点 IP</th><th>TCP 状态</th><th>延迟</th></tr></thead><tbody>' +
      r.nodes
        .map(
          (n) =>
            '<tr><td class="mono">' +
            esc(n.ip) +
            '</td><td><span class="pill ' +
            (n.ok ? "pill-good" : "pill-danger") +
            '">' +
            (n.ok ? "可用" : esc(n.error || "失败")) +
            "</span></td><td>" +
            n.ms +
            " ms</td></tr>",
        )
        .join("") +
      "</tbody></table></div>"
    : "";
  return (
    '<div class="sub-panel net-result">' +
    '<div class="row"><span class="pill ' +
    badgeCls +
    '">' +
    badgeLabel +
    "</span><small>耗时 " +
    r.latencyMs +
    " ms</small></div>" +
    '<div class="kpi-grid kpi-compact">' +
    '<article class="kpi-card"><small>加速方式</small><strong class="kpi-sm">' +
    esc(r.modeLabel || "—") +
    "</strong><small>" +
    (r.proxyConfigured ? "通过代理连接" : "端到端证书校验已开启") +
    "</small></article>" +
    '<article class="kpi-card"><small>当前节点 IP</small><strong class="kpi-sm mono">' +
    esc(r.activeIp || (r.proxyConfigured ? "代理远端" : "系统默认")) +
    "</strong><small>steamcommunity.com:443</small></article>" +
    '<article class="kpi-card"><small>样本返回币种</small><strong class="kpi-sm">' +
    esc(r.currency || "—") +
    "</strong><small>" +
    (r.bid != null ? "Kilowatt Case 求购 " + (r.bid / 100).toFixed(2) : "无求购或请求失败") +
    "</small></article>" +
    (r.cnRef
      ? '<article class="kpi-card"><small>国区参考价（priceoverview）</small><strong class="kpi-sm good">' +
        esc(r.cnRef.lowest || "—") +
        "</strong><small>中位 " +
        esc(r.cnRef.median || "—") +
        " · 24h 量 " +
        esc(r.cnRef.volume || "—") +
        "</small></article>"
      : "") +
    "</div>" +
    nodeTable +
    (r.error ? '<p class="warn">错误：' + esc(r.error) + "</p>" : "") +
    (r.hint ? '<small class="muted">' + esc(r.hint) + "</small>" : "") +
    "</div>"
  );
}
function renderSourceNetwork(net) {
  const mode = net?.mode === "direct" ? "direct" : "watt";
  const modes = [
    ["watt", "Watt 模式（无 SNI 直连隧道 + DoH 故障转移，推荐）"],
    ["direct", "普通直连（不使用隧道）"],
  ];
  const defaultPool = (net?.ipPool || []).join(", ");
  return (
    '<div class="stack">' +
    '<div class="info-banner"><small>仿照 Watt Toolkit 思路，在容器内启动仅限 steamcommunity.com:443 的回环隧道，通过 <b>doh.pub DoH</b> 动态获取真实 Akamai 节点，并在 TLS 握手时<b>省略 SNI</b> 以规避 SNI RST 干扰，失败时自动故障转移到下一节点；<b>无需安装根证书</b>，完整保留 CA 链与 steamcommunity.com 证书域名校验。直连环境下出口 IP 仍为大陆，orderbook 可直接返回国区 CNY。</small></div>' +
    (net?.proxyConfigured
      ? '<div class="sub-panel warn-panel"><b>当前已启用代理：' +
        esc(net.proxyKind) +
        '</b><small>STEAM_PROXY 环境变量生效时，Steam 与汇率请求将走外部代理，内置 Watt 隧道仅在移除代理后生效。</small></div>'
      : "") +
    '<form id="netForm" class="form sub-panel">' +
    '<label>Steam 加速模式<select name="mode">' +
    modes
      .map(
        ([k, lbl]) =>
          '<option value="' + k + '"' + (mode === k ? " selected" : "") + ">" + lbl + "</option>",
      )
      .join("") +
    "</select></label>" +
    '<div id="wattOpts" class="form"' +
    (mode === "watt" ? "" : " hidden") +
    ">" +
    '<label class="check"><input name="noSni" type="checkbox"' +
    (net?.noSni !== false ? " checked" : "") +
    ">省略 TLS SNI（绕过 SNI RST 干扰，保留严格证书校验，推荐）</label>" +
    '<label class="check"><input name="fragment" type="checkbox"' +
    (net?.fragment !== false ? " checked" : "") +
    ">关闭无 SNI 时启用 ClientHello 分片（备用）</label>" +
    '<label>Akamai 节点 IP 池（可选，留空使用内置池 + DoH 自动刷新）<textarea name="customIps" rows="3" placeholder="每行或逗号分隔，例如：&#10;23.15.140.216&#10;23.35.100.199">' +
    esc(net?.customIps || "") +
    "</textarea><small>当前生效节点池：" +
    esc(defaultPool || "内置默认池") +
    "</small></label>" +
    "</div>" +
    '<label class="check"><input name="cnHeader" type="checkbox"' +
    (net?.cnHeader !== false ? " checked" : "") +
    ">请求附带中文区域头（Accept-Language: zh-CN）</label>" +
    '<div class="modal-foot inline-foot">' +
    '<button type="button" id="netReset">恢复默认</button>' +
    '<button type="button" id="netTest">测速与连接测试</button>' +
    '<button type="submit" class="primary">保存加速设置</button>' +
    "</div></form>" +
    '<div id="netTestResult">' +
    renderNetworkTestBox(sourceNetworkTest) +
    "</div></div>"
  );
}
function bindSourceHandlers(s) {
  for (const t of $("body").querySelectorAll("[data-stab]")) {
    t.onclick = () => showSource(t.dataset.stab);
  }
  const obsSearch = $("obsSearch");
  if (obsSearch) {
    const apply = () => {
      sourceFilter = obsSearch.value.trim().toLowerCase();
      for (const el of $("obsList").children) {
        el.hidden = sourceFilter && !el.dataset.name.includes(sourceFilter);
      }
    };
    obsSearch.oninput = apply;
    if (sourceFilter) apply();
  }
  const netForm = $("netForm");
  if (netForm) {
    const modeSel = netForm.elements.mode;
    modeSel.onchange = () => {
      $("wattOpts").hidden = modeSel.value !== "watt";
    };
    netForm.onsubmit = async (e) => {
      e.preventDefault();
      const v = Object.fromEntries(new FormData(netForm));
      const submitBtn = e.submitter || netForm.querySelector('button[type="submit"]');
      submitBtn.disabled = true;
      clearModalError();
      try {
        sourceNetworkCache = await api(
          "steam/network",
          {
            mode: v.mode,
            customIps: (v.customIps || "").trim(),
            noSni: !!v.noSni,
            fragment: !!v.fragment,
            cnHeader: !!v.cnHeader,
          },
          "PUT",
        );
        if (data?.market) data.market.network = sourceNetworkCache;
        message("Steam 加速设置已生效");
        showSource("network");
      } catch (err) {
        message(err.message, true);
      } finally {
        submitBtn.disabled = false;
      }
    };
    $("netReset").onclick = async () => {
      if (!(await askConfirm("清除网页保存的加速设置，恢复环境变量默认？", { title: "恢复默认设置" })))
        return;
      try {
        sourceNetworkCache = await api("steam/network", { reset: true }, "PUT");
        if (data?.market) data.market.network = sourceNetworkCache;
        sourceNetworkTest = null;
        message("已恢复环境变量默认");
        showSource("network");
      } catch (err) {
        message(err.message, true);
      }
    };
    $("netTest").onclick = async () => {
      const btnEl = $("netTest");
      btnEl.disabled = true;
      btnEl.textContent = "测试中…";
      $("netTestResult").innerHTML = '<div class="sub-panel empty">正在测速 Akamai 节点并验证 Steam 订单簿连接…</div>';
      clearModalError();
      try {
        sourceNetworkTest = await api("steam/test", {});
        if ($("netTestResult"))
          $("netTestResult").innerHTML = renderNetworkTestBox(sourceNetworkTest);
      } catch (err) {
        if ($("netTestResult")) $("netTestResult").innerHTML = "";
        message(err.message, true);
      } finally {
        btnEl.disabled = false;
        btnEl.textContent = "测速与连接测试";
      }
    };
  }
}
function showSource(tab = sourceTab) {
  sourceTab = tab;
  const s = data.source,
    d = s.day,
    net = sourceNetworkCache || data.market?.network || {};
  const sampleCount = data.items.filter((i) => observations(i).length).length;
  const statusCls = !s.configured
    ? "pill-muted"
    : s.paused
      ? "pill-warn"
      : s.failures
        ? "pill-danger"
        : "pill-good";
  const tabs = [
    ["overview", "概览"],
    ["samples", "原始观察 (" + sampleCount + ")"],
    ["runs", "采集记录 (" + s.runs.length + ")"],
    ["alerts", "站内提醒 (" + s.alerts.length + ")"],
    ["network", "连接与加速"],
  ];
  const hero =
    '<section class="source-hero">' +
    '<div class="source-hero-main">' +
    '<div class="source-badges">' +
    '<span class="pill ' +
    statusCls +
    '"><i class="status-dot"></i>' +
    esc(sourceLabel()) +
    "</span>" +
    '<span class="pill ' +
    (s.configured ? "pill-blue" : "pill-warn") +
    '">密钥' +
    (s.configured ? "已配置" : "未配置") +
    "</span>" +
    "</div>" +
    '<small>' +
    (s.configured
      ? "最近成功 " +
        local(s.last) +
        " · " +
        (s.paused ? esc(s.paused) : "下次计划 " + local(s.next)) +
        " · 每 " +
        s.interval / 60 +
        " 分钟采集"
      : "未配置 SteamDT 密钥时，仍可使用 Steam 直查与加速功能") +
    "</small></div>" +
    '<div class="actions">' +
    btn("采集设置", "preferences") +
    btn("48h 验证", "validation") +
    (s.configured ? btn("立即采集", "poll", "", "primary") : "") +
    "</div></section>";
  const tabBar =
    '<div class="tab-bar" role="tablist">' +
    tabs
      .map(
        ([k, lbl]) =>
          '<button type="button" role="tab" data-stab="' +
          k +
          '" class="tab-btn' +
          (sourceTab === k ? " active" : "") +
          '" aria-selected="' +
          (sourceTab === k) +
          '">' +
          lbl +
          "</button>",
      )
      .join("") +
    "</div>";
  let content = "";
  if (sourceTab === "network") {
    content = renderSourceNetwork(net);
  } else if (!s.configured && sourceTab !== "alerts" && sourceTab !== "overview") {
    content =
      '<div class="empty">尚未配置 SteamDT 密钥。点击上方「采集设置」添加密钥，或切换到「概览」同步挂刀网 /「连接与加速」配置直连 Steam。</div>';
  } else if (sourceTab === "overview") {
    content = renderSourceOverview(s, d, net);
  } else if (sourceTab === "samples") {
    content = renderSourceSamples();
  } else if (sourceTab === "runs") {
    content = renderSourceRuns(s);
  } else if (sourceTab === "alerts") {
    content = renderSourceAlerts(s);
  }
  show("行情源管理", hero + tabBar + '<div class="tab-panel">' + content + "</div>", {
    size: "lg",
    sub: "SteamDT 采样状态 · Steam 直连加速与诊断",
  });
  bindSourceHandlers(s);
}
let checking = false;
async function checkUpdate() {
  if (
    checking ||
    !data ||
    document.hidden ||
    $("modal").open ||
    $("drawer").open ||
    $("confirmModal").open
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
    '<div class="row"><h2>信号记录</h2></div>' +
    (r.signals.length
      ? '<div class="signal-list">' +
        r.signals.map(reviewEntry).join("") +
        "</div>"
      : "<p>期间没有真实信号。</p>")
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
        '<div class="stack">' +
          '<div class="info-banner"><div class="row"><div class="actions"><span class="pill pill-good"><i class="status-dot"></i>站内通知已开启</span><span class="pill ' +
          (external ? "pill-blue" : "pill-muted") +
          '">' +
          (external ? "外部渠道已启用" : "仅站内提醒") +
          '</span></div><div class="actions">' +
          btn("管理通知渠道", "manageChannels") +
          '<button id="reloadChannels">刷新状态</button></div></div><small>' +
          esc(s.warning) +
          "</small></div>" +
          (s.error ? '<p class="warn">' + esc(s.error) + "</p>" : "") +
          (s.channels.length
            ? s.channels
                .map(
                  (c, n) =>
                    '<section class="sub-panel"><div class="row"><div><b>' +
                    kinds[c.kind] +
                    " · " +
                    esc(c.id) +
                    "</b><small>" +
                    esc(c.mask) +
                    " · 最近接受 " +
                    local(c.last) +
                    '</small></div><div class="actions"><span class="pill ' +
                    (c.active ? "pill-good" : "pill-muted") +
                    '">' +
                    (c.active
                      ? "已订阅"
                      : c.allowed
                        ? "未启用"
                        : "仅限测试") +
                    '</span><span class="pill pill-blue">' +
                    esc(c.state) +
                    '</span></div></div><div class="actions" data-channel="' +
                    n +
                    '"><button data-op="test" class="btn-sm">发送测试</button>' +
                    (c.state === "平台已接受"
                      ? '<button class="primary btn-sm" data-op="confirm">本人已收到</button>'
                      : "") +
                    '<button data-op="routes" class="btn-sm">订阅与顺序</button>' +
                    (c.verified
                      ? '<button data-op="revoke" class="btn-sm">撤销验证</button>'
                      : "") +
                    "</div></section>",
                )
                .join("")
            : '<div class="empty">尚未配置外部渠道，点击上方「管理通知渠道」添加。</div>') +
          '<section class="sub-panel"><h3>通知记录</h3>' +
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
                '<span class="pill pill-muted">' +
                  esc(l.state || "已记录") +
                  (l.state === "等待" ? " · " + local(l.next) : "") +
                  "</span>",
              ),
            )
            .join("") || '<p class="muted">暂无通知</p>') +
          "</section></div>",
        { size: "lg", sub: "站内通知与外部推送渠道状态" },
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
      if (!(await askConfirm(c.id + " · " + c.mask + "\n" + prompt, { title: "确认通知操作", danger: op === "revoke" }))) return;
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
        message(e.message, true);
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
    '<form class="form" id="routing"><div class="info-banner"><b>' +
      esc(c.id) +
      "</b><small>" +
      esc(c.mask) +
      '</small></div><label class="toggle"><input name="active" type="checkbox" ' +
      (c.active ? "checked " : "") +
      (c.verified && c.allowed ? "" : "disabled") +
      '>启用日常通知</label><small class="muted">渠道可用且本人确认后才可开启。群组仅允许折扣消息。保存会取消该渠道旧任务。</small><div class="actions">' +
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
      '</div><div class="form-grid">' +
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
      '</div><div class="modal-foot inline-foot">' +
      '<button type="button" id="routeCancel">返回</button>' +
      '<button class="primary">保存订阅</button></div></form>',
    { size: "md", onBack: () => notifications() },
  );
  $("routeCancel").onclick = () => notifications();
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
    '<div class="row"><h2>长期分析</h2><div class="actions"><button id="quickReview">七折观察 ↓</button></div></div><form id="analysisFilters" class="actions">' +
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
const remoteHttp =
  location.protocol === "http:" &&
  !["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);
const secretNote =
  "<small>网页录入的凭据以明文保存在数据库及备份中，保存后不回显。" +
  (remoteHttp ? "当前 HTTP 连接未加密。" : "") +
  "</small>";
async function sourcePreferences(onBack = null) {
  const s = await api("preferences");
  const keyStatus = s.webKey
    ? "已使用网页密钥"
    : s.configured
      ? "已使用文件密钥"
      : "尚未配置密钥";
  form(
    "SteamDT 采集设置",
    '<div class="info-banner"><div class="row"><span class="pill ' +
      (s.configured ? "pill-good" : "pill-warn") +
      '">' +
      keyStatus +
      "</span><small>留空保留当前密钥</small></div></div>" +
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
      '<div class="form-grid">' +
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
      "</div>" +
      "<small>实际周期取两者中的较长时间。接口限流期间仍需等待。</small>" +
      '<section class="sub-panel"><h3>单件买入手续费</h3><small>普通买入默认额外费用为 0 分，不计卖家、充值和提现费用。留空不参与折扣计算。</small><div class="form-grid-3">' +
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
      "</div></section>" +
      '<label class="check"><input name="verified" type="checkbox"' +
      (s.verified ? " checked" : "") +
      ">已核实人民币买价和买费（自定义非零买费时勾选）</label>" +
      '<div><button type="button" id="resetSource">恢复文件和环境变量设置</button></div>',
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
    { size: "md", sub: "API 密钥、周期与买入附加费用", onBack },
  );
  $("resetSource").onclick = async () => {
    if (
      !(await askConfirm("清除网页密钥、采集周期和手续费设置，恢复部署配置？", {
        title: "恢复部署配置",
        danger: true,
      }))
    )
      return;
    try {
      await api("preferences", { reset: true }, "PUT");
      await refresh();
      if (onBack) onBack();
      else $("modal").close();
      message("已恢复部署配置");
    } catch (e) {
      message(e.message, true);
    }
  };
}
const channelFields = {
  qq_official: [
    ["app", "AppID（QQ 开放平台）", "text"],
    ["secret", "AppSecret / BotSecret", "password"],
    ["target", "目标 openid（可留空，通过 Webhook 捕获）", "text"],
  ],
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
const qqGuideHtml =
  '<details class="sub-panel collapsible">' +
  '<summary><div class="obs-summary"><b>QQ 官方机器人 Webhook 教程与官方链接</b><span class="pill pill-blue">自动捕获 openid</span></div></summary>' +
  '<div class="stack">' +
  '<ol class="guide-steps">' +
  '<li>登录 ' + link("QQ 开放平台", "https://q.qq.com/") + ' 创建机器人，在「开发设置」复制 <b>AppID</b> 和 <b>AppSecret</b>，并将出口 IP 加入白名单。</li>' +
  '<li>在本页点「添加渠道 → QQ 官方机器人」，填入 AppID 与 AppSecret（<code>openid</code> 可先留空）并保存。</li>' +
  '<li>通过公网 HTTPS 反代暴露下方回调地址 <code>https://你的域名/api/webhooks/qq/渠道编号</code>（支持 80/443/8080/8443 端口），填入 QQ 开放平台「回调配置」。保存时会自动通过 <b>op: 13 Ed25519 验证</b>。</li>' +
  '<li>订阅 <code>C2C_MESSAGE_CREATE</code>（单聊）或 <code>GROUP_AT_MESSAGE_CREATE</code>（群 @），给机器人发一条消息。</li>' +
  '<li>回到本页刷新「已捕获的 openid」并点 <b>一键绑定</b>，再到「通知与渠道」发送测试消息确认收件。</li>' +
  '</ol>' +
  '<div class="actions">' +
  link("官方开发文档", "https://bot.q.qq.com/wiki/") +
  link("AccessToken 说明", "https://bot.q.qq.com/wiki/develop/api-v2/dev-prepare/access-token.html") +
  link("Webhook 签名文档", "https://bot.q.qq.com/wiki/develop/api-v2/dev-prepare/interface-framework/event-emit.html") +
  link("消息发送 API", "https://bot.q.qq.com/wiki/develop/api-v2/server-inter/message/send-receive/send.html") +
  '</div>' +
  '<small class="muted">回调端点仅使用 Ed25519 验签放行（参考 qqbot_push.py），无需登录 Cookie；未配置公网 HTTPS 时，也可手动填写已知的 openid。</small>' +
  '</div></details>';
async function manageChannels() {
  const [{ channels }, capturedRes] = await Promise.all([
    api("preferences"),
    api("notifications/qq-official/captured").catch(() => ({ items: [] })),
  ]);
  const qqChannels = channels.filter((c) => c.kind === "qq_official");
  const captured = capturedRes.items || [];
  const callbackSection = qqChannels.length
    ? '<section class="sub-panel"><div class="row"><h3>QQ 官方机器人 Webhook 回调</h3><div class="actions"><button type="button" id="refreshQqCap" class="btn-sm">刷新捕获</button>' +
      (captured.length ? '<button type="button" id="clearQqCap" class="btn-sm">清空</button>' : "") +
      "</div></div>" +
      qqChannels
        .map((c) => {
          const whUrl = location.origin + "/api/webhooks/qq/" + encodeURIComponent(c.id);
          return row(
            "<b>" + esc(c.id) + '</b><small class="mono">' + esc(whUrl) + "</small>",
            '<button type="button" class="btn-sm" data-copy-wh="' + esc(whUrl) + '">复制回调</button>',
          );
        })
        .join("") +
      (captured.length
        ? '<div class="stack" style="margin-top:8px">' +
          captured
            .map(
              (x, idx) =>
                row(
                  '<span class="pill pill-muted">' +
                    (x.kind === "groups" ? "群聊" : "单聊") +
                    '</span> <b class="mono">' +
                    esc(x.openid) +
                    "</b><small>" +
                    esc(x.channelId) +
                    " · " +
                    esc(x.event) +
                    " · " +
                    local(x.at) +
                    "</small>",
                  '<button type="button" class="btn-sm primary" data-bind-qq="' + idx + '">一键绑定</button>',
                ),
            )
            .join("") +
          "</div>"
        : '<small class="muted">暂未捕获到 openid。配置好回调地址后给机器人发一条消息，再点「刷新捕获」。</small>') +
      "</section>"
    : "";
  show(
    "管理通知渠道",
    '<div class="stack"><div class="info-banner"><small>网页渠道可在这里替换或删除；部署目录中的文件渠道不受影响。</small></div>' +
      (channels.length
        ? '<div class="sub-panel">' +
          channels
            .map((c, i) =>
              row(
                "<b>" + esc(c.id) + '</b> <span class="pill pill-muted">' + esc(kinds[c.kind] || c.kind) + "</span>",
                '<div class="actions"><button data-test-ch="' +
                  i +
                  '" class="btn-sm">测试</button><button data-edit="' +
                  i +
                  '" class="btn-sm">替换</button><button data-remove="' +
                  i +
                  '" class="btn-sm">删除</button></div>',
              ),
            )
            .join("") +
          "</div>"
        : '<div class="empty">还没有添加网页渠道</div>') +
      '<div id="channelListTest" hidden></div>' +
      callbackSection +
      qqGuideHtml +
      '<div class="modal-foot inline-foot">' +
      btn("测试与订阅", "notifications") +
      '<button class="primary" id="newChannel">添加渠道</button>' +
      "</div></div>",
    { size: "lg", sub: "QQ 官方机器人 / Bark / Webhook / Telegram / SMTP / OneBot" },
  );
  $("newChannel").onclick = () => channelForm();
  if ($("refreshQqCap")) $("refreshQqCap").onclick = () => manageChannels();
  if ($("clearQqCap"))
    $("clearQqCap").onclick = async () => {
      if (!(await askConfirm("清空已捕获的 openid 记录？", { title: "清空捕获记录" }))) return;
      await api("notifications/qq-official/clear", {});
      await manageChannels();
    };
  for (const b of $("body").querySelectorAll("[data-copy-wh]"))
    b.onclick = async () => {
      try {
        await navigator.clipboard.writeText(b.dataset.copyWh);
        message("已复制 Webhook 回调地址");
      } catch {
        show(
          "复制回调地址",
          '<input readonly value="' + esc(b.dataset.copyWh) + '" id="copyFallback">',
          { size: "sm" },
        );
        $("copyFallback")?.select();
      }
    };
  for (const b of $("body").querySelectorAll("[data-bind-qq]"))
    b.onclick = async () => {
      const x = captured[+b.dataset.bindQq];
      if (
        !(await askConfirm(
          "将 openid「" + x.openid + "」（" + (x.kind === "groups" ? "群聊" : "单聊") + "）绑定到渠道「" + x.channelId + "」？",
          { title: "绑定 openid" },
        ))
      )
        return;
      try {
        await api("notifications/qq-official/bind", x);
        message("已绑定 openid，请前往「通知与渠道」发送测试");
        await manageChannels();
      } catch (e) {
        message(e.message, true);
      }
    };
  for (const b of $("body").querySelectorAll("[data-test-ch]"))
    b.onclick = async () => {
      const { id } = channels[b.dataset.testCh];
      const box = $("channelListTest");
      b.disabled = true;
      const oldText = b.textContent;
      b.textContent = "测试中…";
      box.hidden = false;
      box.className = "sub-panel muted";
      box.textContent = "正在测试渠道「" + id + "」…";
      try {
        const r = await api("preferences/channel/test", { id });
        box.className = "sub-panel " + (r.ok ? "ok-panel" : "warn-panel");
        box.innerHTML =
          '<div class="row"><span class="pill ' +
          (r.ok ? "pill-good" : "pill-danger") +
          '">' +
          (r.ok ? "✓ 配置正确" : "✕ 测试失败") +
          "</span><small>" +
          esc(id) +
          " · " +
          r.latencyMs +
          " ms</small></div><small>" +
          esc(r.message) +
          "</small>";
      } catch (e) {
        box.className = "sub-panel warn-panel";
        box.innerHTML =
          '<div class="row"><span class="pill pill-danger">✕ 请求失败</span></div><small>' +
          esc(e.message) +
          "</small>";
      } finally {
        b.disabled = false;
        b.textContent = oldText;
      }
    };
  for (const b of $("body").querySelectorAll("[data-edit]"))
    b.onclick = () => channelForm(channels[b.dataset.edit]);
  for (const b of $("body").querySelectorAll("[data-remove]"))
    b.onclick = async () => {
      const { id } = channels[b.dataset.remove];
      if (!(await askConfirm("删除渠道 " + id + " 并取消其等待中的通知？", { title: "删除通知渠道", danger: true }))) return;
      try {
        await api("preferences/channel", { id, remove: true }, "PUT");
        await manageChannels();
      } catch (e) {
        message(e.message, true);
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
                qq_official: "QQ 官方机器人（Webhook）",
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
      '<div id="channelFormTest" hidden></div>' +
      secretNote +
      '<div class="actions"><button type="button" id="testChannelDraft" class="btn-sm">测试当前配置</button><small class="muted">不保存也可先验证凭据与连通性（不会暂停已有订阅）。</small></div>' +
      "<small>保存后到「通知与渠道」确认收件并开启订阅。更换凭据会取消旧任务并重置验证。</small>",
    "保存渠道",
    (v) => {
      const { id, kind, target_type, ...data } = v;
      for (const [k, , type] of channelFields[kind]) {
        if (type === "number") {
          data[k] = Number(data[k]);
          if (!Number.isSafeInteger(data[k])) throw Error("请输入有效整数");
        }
        if (data[k] === "" && !(kind === "qq_official" && k === "target")) delete data[k];
      }
      return api(
        "preferences/channel",
        { id, kind, target_type, data, replace: !!old },
        "PUT",
      );
    },
    { size: "md", onBack: () => manageChannels() },
  );
  const kind = $("entry").elements.kind;
  kind.value = old?.kind || "qq_official";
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
              ((kind.value === "onebot" && k === "token") ||
              (kind.value === "qq_official" && k === "target")
                ? ""
                : "required"),
          ),
        )
        .join("") +
      (kind.value === "onebot" || kind.value === "qq_official"
        ? select(
            "接收目标",
            "target_type",
            option("users", "个人 / 单聊") + option("groups", "群组 / 群聊"),
          )
        : "") +
      (kind.value === "qq_official"
        ? '<div class="info-banner"><small>AppID 与 AppSecret 在 ' +
          link("QQ 开放平台", "https://q.qq.com/") +
          " → 机器人 → 开发设置 获取。openid 可先留空，保存后在「管理通知渠道」复制回调地址完成 Webhook 验证与自动捕获。</small></div>"
        : "");
  };
  kind.onchange();
  $("testChannelDraft").onclick = async () => {
    const f = $("entry");
    const box = $("channelFormTest");
    const raw = Object.fromEntries(new FormData(f));
    const { id, kind: k, target_type, ...payload } = raw;
    try {
      for (const [key, , type] of channelFields[k]) {
        if (type === "number") {
          payload[key] = Number(payload[key]);
          if (!Number.isSafeInteger(payload[key])) throw Error("请输入有效整数");
        }
        if (payload[key] === "" && !(k === "qq_official" && key === "target"))
          delete payload[key];
      }
    } catch (err) {
      box.hidden = false;
      box.className = "sub-panel warn-panel";
      box.textContent = err.message;
      return;
    }
    const btnEl = $("testChannelDraft");
    btnEl.disabled = true;
    btnEl.textContent = "测试中…";
    box.hidden = false;
    box.className = "sub-panel muted";
    box.textContent = "正在验证配置并测试连通性…";
    try {
      const r = await api("preferences/channel/test", {
        id: (id || "draft-test").trim() || "draft-test",
        kind: k,
        target_type,
        data: payload,
      });
      box.className = "sub-panel " + (r.ok ? "ok-panel" : "warn-panel");
      box.innerHTML =
        '<div class="row"><span class="pill ' +
        (r.ok ? "pill-good" : "pill-danger") +
        '">' +
        (r.ok ? "✓ 配置正确" : "✕ 测试失败") +
        "</span><small>" +
        r.latencyMs +
        " ms</small></div><small>" +
        esc(r.message) +
        "</small>";
    } catch (err) {
      box.className = "sub-panel warn-panel";
      box.innerHTML =
        '<div class="row"><span class="pill pill-danger">✕ 校验失败</span></div><small>' +
        esc(err.message) +
        "</small>";
    } finally {
      btnEl.disabled = false;
      btnEl.textContent = "测试当前配置";
    }
  };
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
      "<p>通过 SteamDT 获取最新报价。没有密钥也可以先跳过，稍后在「行情源 → 采集设置」中接入。</p>" +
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
        : '<button type="submit" name="skip" formnovalidate>暂不接入，稍后设置</button>');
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
        await api("setup", { password: v.password, remember: true });
        form.reset();
      } else if (step === "source") {
        const skip = button?.name === "skip";
        if (
          skip &&
          v.key.trim() &&
          !(await askConfirm("放弃刚输入的密钥并跳过采集设置？", { title: "跳过配置" }))
        )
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
