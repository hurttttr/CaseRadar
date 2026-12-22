"use strict";
function hangknifeItemUrl(itemName) {
  return (
    "https://www.hangknife.com/#/ItemPage?marketHashName=" +
    encodeURIComponent(itemName || "")
  );
}
function steamMarketUrl(itemName) {
  return (
    "https://steamcommunity.com/market/listings/730/" +
    encodeURIComponent(itemName || "")
  );
}
function srcLabel(code) {
  return (
    {
      "steam-direct": "Steam 直连",
      "steam-stale": "Steam 缓存",
      hangknife: "挂刀网",
      steamdt: "SteamDT",
      none: "缺失",
    }[code] || esc(code || "未知")
  );
}
function autoCheckHtml(r) {
  const b = r.best;
  const st = r.steam || {};
  const hasBest = b && b.platform;
  const steamTag =
    st.chosenSource === "steam-direct"
      ? ["Steam 直连实时", "pill-good"]
      : st.chosenSource === "hangknife"
        ? [st.stale ? "挂刀网参考（较旧）" : "挂刀网补全", st.stale ? "pill-warn" : "pill-blue"]
        : st.chosenSource === "steamdt"
          ? ["SteamDT 原始", "pill-muted"]
          : ["缺 Steam 求购", "pill-danger"];
  const rows = (r.platforms || [])
    .map((p) => {
      const sdAge = p.steamdtAt ? ageLabel({ at: p.steamdtAt }) : "—";
      const hkAge = p.hangknifeAt ? ageLabel({ at: p.hangknifeAt }) : "—";
      const isBest = hasBest && b.platform === p.platform;
      return (
        "<tr><td>" +
        (p.url ? link(esc(p.platform), p.url) : "<b>" + esc(p.platform) + "</b>") +
        (isBest ? ' <span class="best-badge">最低</span>' : "") +
        "</td><td>" +
        money(p.steamdtAsk) +
        (p.steamdtAt ? "<small>" + esc(sdAge) + "</small>" : "") +
        "</td><td>" +
        money(p.hangknifeAsk) +
        (p.hangknifeAt ? "<small>" + esc(hkAge) + "</small>" : "") +
        "</td><td>" +
        (p.ratio ? "<b>" + esc(p.ratio) + " 折</b>" : "—") +
        (p.chosenSource !== "none"
          ? "<small>" + srcLabel(p.chosenSource) + "</small>"
          : "") +
        "</td></tr>"
      );
    })
    .join("");
  const steamErrNote = st.directError
    ? '<small class="warn">Steam 直连未返回：' + esc(st.directError) + "（已自动回退挂刀网/SteamDT）</small>"
    : "";
  const hkErrNote = r.hangknifeError
    ? '<small class="warn">挂刀网请求提示：' + esc(r.hangknifeError) + "</small>"
    : "";
  return (
    '<div class="checkResult">' +
    '<div class="row">' +
    '<div class="obs-status-wrap"><span class="pill ' +
    steamTag[1] +
    '">' +
    steamTag[0] +
    "</span>" +
    (r.cached ? '<span class="pill pill-muted">15s 缓存</span>' : '<span class="pill pill-good">本次实时请求</span>') +
    "</div>" +
    '<div class="actions">' +
    btn("重新核价", "recheck", r.item, "btn-sm") +
    btn("手工录入", "manualQuote", r.item, "btn-sm") +
    "</div></div>" +
    (hasBest
      ? '<div class="kpi-grid kpi-compact">' +
        '<article class="kpi-card"><small>最优折扣（' +
        esc(b.platform) +
        '）</small><strong>' +
        esc(b.ratio) +
        " 折</strong><small>" +
        (b.hit ? "✓ 达到" : "未达到") +
        " " +
        (r.target / 1000).toFixed(2) +
        " 折目标</small></article>" +
        '<article class="kpi-card"><small>含费成本</small><strong>' +
        money(b.cost) +
        "</strong><small>" +
        money(b.ask) +
        " + 买费 " +
        money(b.fee) +
        " · " +
        srcLabel(b.buySource) +
        "</small></article>" +
        '<article class="kpi-card"><small>Steam 净到</small><strong>' +
        money(b.net) +
        "</strong><small>求购 " +
        money(b.bid) +
        " · " +
        srcLabel(b.steamSource) +
        (b.steamAt ? " · " + esc(ageLabel({ at: b.steamAt })) : "") +
        "</small></article>" +
        '<article class="kpi-card"><small>含费上限 / 压力</small><strong>' +
        money(b.ceiling) +
        "</strong><small>-5% " +
        esc(b.down5) +
        " 折 · -10% " +
        esc(b.down10) +
        " 折</small></article></div>"
      : '<p class="warn">暂未获取到完整的双侧报价（缺少有效买入价或 Steam 求购）。</p>') +
    '<div class="table-wrap"><table class="data-table"><thead><tr><th>平台</th><th>SteamDT 在售</th><th>挂刀网在售</th><th>实时核算</th></tr></thead><tbody>' +
    rows +
    "<tr><td>" +
    link("Steam 市场", r.links?.STEAM || steamMarketUrl(r.name)) +
    "</td><td>" +
    money(st.steamdtBid) +
    (st.steamdtAt ? "<small>" + esc(ageLabel({ at: st.steamdtAt })) + "</small>" : "<small>无求购</small>") +
    "</td><td>" +
    money(st.hangknifeBid) +
    (st.hangknifeAt ? "<small>求购 · " + esc(ageLabel({ at: st.hangknifeAt })) + "</small>" : "") +
    "</td><td>" +
    (st.chosenBid ? money(st.chosenBid) + "<small>净到 " + money(st.chosenNet) + "</small>" : "—") +
    "</td></tr></tbody></table></div>" +
    steamErrNote +
    hkErrNote +
    '<small class="muted">核价时间 ' +
    local(r.checked) +
    " · 一次请求同时查询 Steam 直连订单簿与挂刀网（hangknife.com），结果仅作即时核对并刷新展示缓存。</small></div>"
  );
}
async function fetchAndRenderAutoCheck(box, itemId, reqVersion) {
  if (!box) return;
  box.innerHTML =
    '<div class="empty">正在自动请求一次 Steam 直连与挂刀网最新核价…</div>';
  try {
    const r = await api("items/" + itemId + "/check", {});
    if (!data || reqVersion !== version || !box.isConnected) return;
    box.innerHTML = autoCheckHtml(r);
  } catch (err) {
    if (!data || reqVersion !== version || !box.isConnected) return;
    box.innerHTML =
      '<div class="row"><small class="warn">自动核价失败：' +
      esc(err.message) +
      '</small><div class="actions">' +
      btn("重试", "recheck", itemId, "btn-sm") +
      btn("手工录入", "manualQuote", itemId, "btn-sm") +
      "</div></div>";
  }
}
async function autoCheck(i, onBack = () => showSource("samples")) {
  show(
    "自动核价 · " + i.name,
    '<div class="actions">' +
      link("挂刀网直达", hangknifeItemUrl(i.name)) +
      link("Steam 市场", steamMarketUrl(i.name)) +
      Object.entries(i.links || {})
        .filter(([p]) => ["BUFF", "UU", "C5"].includes(p))
        .map(([p, url]) => link("去 " + esc(p) + " 购买", url))
        .join(" ") +
      btn("复制名称", "copy", i.id) +
      '</div><section id="autoCheckBox" class="sub-panel"></section>',
    { size: "lg", sub: "自动请求一次 Steam 直连与挂刀网三源核对", onBack },
  );
  await fetchAndRenderAutoCheck($("autoCheckBox"), i.id, version);
}
function checkSummary(x) {
  const outcome =
    x.buyResult === "一致" && x.steamResult === "一致" && x.synced;
  return (
    '<section class="checkResult">' +
    '<div class="row">' +
    '<span class="pill ' +
    (outcome ? "pill-good" : "pill-warn") +
    '">' +
    (outcome ? "双侧原价一致" : "仅供手工参考") +
    "</span>" +
    "<small>" +
    local(x.checked) +
    " · " +
    esc(x.platform) +
    "</small></div>" +
    "<h3>" +
    name(x.item) +
    "</h3>" +
    '<div class="kpi-grid kpi-compact">' +
    '<article class="kpi-card"><small>核算折扣</small><strong>' +
    esc(x.ratio) +
    ' 折</strong><small>' +
    (x.hit ? "✓ 达到" : "未达到") +
    " " +
    x.target / 1000 +
    " 折目标</small></article>" +
    '<article class="kpi-card"><small>含费成本</small><strong>' +
    money(x.cost) +
    "</strong><small>" +
    money(x.ask) +
    " + 买费 " +
    money(x.fee) +
    "</small></article>" +
    '<article class="kpi-card"><small>Steam 净到</small><strong>' +
    money(x.net) +
    "</strong><small>买方支付 " +
    money(x.bid) +
    "</small></article>" +
    '<article class="kpi-card"><small>含费上限</small><strong>' +
    money(x.ceiling) +
    "</strong><small>目标 " +
    x.target / 1000 +
    " 折</small></article>" +
    "</div>" +
    '<div class="sub-panel"><h4>SteamDT 第 ' +
    x.run +
    " 轮对照</h4>" +
    '<div class="table-wrap"><table class="data-table"><thead><tr><th>平台</th><th>对照结果</th><th>原始报价</th><th>源时间</th></tr></thead><tbody>' +
    "<tr><td>" +
    esc(x.platform) +
    "</td><td>" +
    esc(x.buyResult) +
    "</td><td>" +
    rawPrice(x.rawBuy?.ask) +
    "</td><td>" +
    local(x.rawBuy?.at) +
    "</td></tr>" +
    "<tr><td>Steam</td><td>" +
    esc(x.steamResult) +
    "</td><td>" +
    rawPrice(x.rawSteam?.bid) +
    "</td><td>" +
    local(x.rawSteam?.at) +
    "</td></tr>" +
    "</tbody></table></div>" +
    "<small>买入核对 " +
    local(x.buyAt) +
    " · Steam 核对 " +
    local(x.steamAt) +
    (x.synced ? "" : " · 双侧时间缺失或不同步") +
    "</small></div></section>"
  );
}
function manualQuote(i, onBack = () => showSource("samples")) {
  const sample = data.source.samples?.find((q) => q.name === i.name);
  const run = sample?.run ?? data.source.run;
  const url = steamMarketUrl(i.name);
  const hkUrl = hangknifeItemUrl(i.name);
  const fields =
    '<div class="info-banner"><div class="row"><b>' +
    name(i.id) +
    "</b><div class=\"actions\">" +
    link("挂刀网直达", hkUrl) +
    link("打开 Steam 市场", url) +
    "</div></div><small>对照 SteamDT 第 " +
    run +
    " 轮 · " +
    local(sample?.sampled ?? data.source.last) +
    "。请按出售窗口当前最高求购价核实单件金额，缺少求购或净到时请勿提交。</small></div>" +
    '<div class="form-grid">' +
    select(
      "买入平台",
      "platform",
      option("BUFF", "BUFF") + option("UU", "UU / YOUPIN"),
    ) +
    input("单件买费（元，免费填 0）", "fee", "0", "number", 'required min="0" step="0.01"') +
    "</div>" +
    '<div id="rawReference" class="sub-panel"></div>' +
    '<div class="form-grid">' +
    input("买入核对时间 · 上海", "buyAt", dt(current()), "datetime-local") +
    moneyInput("原平台单件在售", "ask") +
    input("Steam 核对时间 · 上海", "steamAt", dt(current()), "datetime-local") +
    moneyInput("最高求购 · 买方支付", "bid") +
    moneyInput("出售窗口 · 卖方净到", "net") +
    "</div>" +
    '<label class="check"><input type="checkbox" name="confirmed" required>已核对人民币钱包、对应商品、单件价格与实际费用</label>' +
    '<small class="muted">仅保存人工核算和原始对照，不会写入自动行情、覆盖率或触发提醒。</small>';
  form(
    "手工核实净到",
    fields,
    "保存并核算",
    async (v) => {
      const x = await api("validation", {
        run,
        item: i.id,
        platform: v.platform,
        confirmed: v.confirmed === "on",
        currency: "CNY",
        buyAt: seconds(v.buyAt),
        steamAt: seconds(v.steamAt),
        ask: fen(v.ask),
        fee: fen(v.fee),
        bid: fen(v.bid),
        net: fen(v.net),
      });
      show(
        "人工核价结果",
        checkSummary(x) +
          '<div class="modal-foot inline-foot">' +
          btn("查看 48h 验证", "validation") +
          btn("返回原始观察", "sourceSamples", "", "primary") +
          "</div>",
        { size: "md", sub: i.name, onBack },
      );
      return false;
    },
    { size: "md", sub: i.name, onBack },
  );
  const field = $("entry").elements.platform;
  field.onchange = () => {
    const raw = observations(i),
      buy = raw.find((q) => q.platform === field.value),
      steam = raw.find((q) => q.platform === "STEAM");
    $("rawReference").innerHTML =
      '<div class="row"><small>参考 · ' +
      esc(field.value) +
      " 原始在售 <b>" +
      rawPrice(buy?.ask) +
      "</b>（" +
      ageLabel(buy) +
      "）</small><small>Steam 原始求购 <b>" +
      rawPrice(steam?.bid) +
      "</b>（" +
      ageLabel(steam) +
      "）</small></div>";
  };
  field.onchange();
}
async function showValidation(onBack = () => showSource()) {
  show("48 小时行情验证", '<div id="validationReport" class="empty">读取核对记录…</div>', {
    size: "lg",
    sub: "近 48 小时定时采样覆盖与人工核价对照",
    onBack,
  });
  const box = $("validationReport");
  const r = await api("validation");
  if (!data || !box.isConnected) return;
  const complete = r.elapsed != null && r.elapsed >= 172800;
  const results = r.rows
    .map((x) => {
      const c = x.checks;
      const lv = x.live || { total: 0, paired: 0 };
      const livePct = lv.total ? Math.round((lv.paired / lv.total) * 100) : 0;
      const sdNote =
        x.paired === 0 && x.reasons?.some((y) => y.label.includes("求购"))
          ? "SteamDT 无求购"
          : x.reasons.map((y) => esc(y.label) + " " + y.n).join(" · ");
      const liveText = lv.total
        ? livePct + "% (" + lv.paired + "/" + lv.total + ")"
        : "待直连采样";
      const sdText =
        x.paired === 0 && x.expected > 0
          ? "无求购 (0/" + x.expected + ")"
          : fraction(x.paired, x.expected);
      return (
        "<tr><td><b>" +
        esc(x.name) +
        "</b><small>" +
        (lv.total ? "实盘配对 " + lv.paired + " 次 · " : "") +
        esc(sdNote) +
        "</small></td><td>" +
        esc(x.platform) +
        '</td><td><span class="pill ' +
        (livePct >= 90 ? "pill-good" : livePct > 0 ? "pill-warn" : "pill-muted") +
        '">' +
        liveText +
        '</span></td><td><span class="pill pill-muted">' +
        sdText +
        "</span></td><td>" +
        (c.total ? c.both + " / 3<small>共 " + c.total + " 次</small>" : "未核对") +
        "</td></tr>"
      );
    })
    .join("");
  const history = r.history
    .map(
      (x) =>
        '<details class="obs-item"><summary><div class="obs-summary"><span class="obs-name">' +
        name(x.item) +
        '</span><div class="obs-meta"><span class="pill pill-muted">' +
        esc(x.platform) +
        '</span><span class="pill pill-blue">' +
        esc(x.ratio) +
        " 折</span><small>" +
        local(x.checked) +
        "</small></div></div></summary><div class=\"obs-body\">" +
        checkSummary(x) +
        "</div></details>",
    )
    .join("");
  const available = data.items.filter((i) => observations(i).length);
  box.className = "stack";
  box.innerHTML =
    '<div class="info-banner"><div class="row"><span class="pill ' +
    (complete ? "pill-good" : "pill-warn") +
    '">' +
    (complete ? "已到 48 小时观察时长" : "观察时间不足") +
    "</span><small>" +
    local(r.from) +
    " 至 " +
    local(r.now) +
    " · 上海时间</small></div><small>「实盘双侧覆盖」统计 SteamDT 买入价 + Steam 直连求购价的真实合并采样（当前已覆盖 " +
    (r.steamDirectItems ?? 0) +
    " 件）。SteamDT 单源接口不返回 Steam 求购价（bid=0），故单源覆盖常为 0%，不影响实时算折与提醒。人工核价为可选抽检。</small></div>" +
    '<section class="sub-panel"><div class="row"><h3>采样覆盖明细</h3><small>' +
    r.rows.length +
    " 组</small></div>" +
    (results
      ? '<div class="table-wrap"><table class="data-table"><thead><tr><th>商品</th><th>平台</th><th>实盘双侧覆盖</th><th>SteamDT单源</th><th>人工核价</th></tr></thead><tbody>' +
        results +
        "</tbody></table></div>"
      : '<div class="empty">暂无自动采样</div>') +
    "</section>" +
    (available.length
      ? '<section class="sub-panel"><div class="row"><h3>一键自动核价</h3><small>点击商品自动请求一次最新报价，无需手动填写</small></div><div class="chip-grid">' +
        available
          .map((i) => btn(name(i.id), "autoCheck", i.id, "chip-btn"))
          .join("") +
        "</div></section>"
      : "") +
    '<section class="sub-panel"><div class="row"><h3>人工核价记录</h3><small>最近 ' +
    r.history.length +
    " 条</small></div>" +
    (history || '<div class="empty">还没有核对记录</div>') +
    "</section>";
}
