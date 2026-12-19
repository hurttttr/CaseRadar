"use strict";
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
  const url =
    "https://steamcommunity.com/market/listings/730/" +
    encodeURIComponent(i.name);
  const fields =
    '<div class="info-banner"><div class="row"><b>' +
    name(i.id) +
    "</b>" +
    link("打开 Steam 市场", url) +
    "</div><small>对照 SteamDT 第 " +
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
      const pct = x.expected ? Math.round((x.paired / x.expected) * 100) : 0;
      return (
        "<tr><td><b>" +
        esc(x.name) +
        '</b><small>' +
        x.reasons.map((y) => esc(y.label) + " " + y.n).join(" · ") +
        "</small></td><td>" +
        esc(x.platform) +
        '</td><td><span class="pill ' +
        (pct >= 90 ? "pill-good" : pct > 0 ? "pill-warn" : "pill-muted") +
        '">' +
        fraction(x.paired, x.expected) +
        "</span></td><td>" +
        fraction(x.priced, x.paired) +
        "</td><td>" +
        c.both +
        " / 3<small>共 " +
        c.total +
        " 次</small></td></tr>"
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
    " · 上海时间</small></div><small>自动覆盖按定时轮次统计。人工原价按元对照，达到三次仍需确认单位、费用与钱包，不自动启用提醒。</small></div>" +
    '<section class="sub-panel"><div class="row"><h3>采样覆盖明细</h3><small>' +
    r.rows.length +
    " 组</small></div>" +
    (results
      ? '<div class="table-wrap"><table class="data-table"><thead><tr><th>商品</th><th>平台</th><th>自动双侧</th><th>核费覆盖</th><th>同步一致</th></tr></thead><tbody>' +
        results +
        "</tbody></table></div>"
      : '<div class="empty">暂无自动采样</div>') +
    "</section>" +
    (available.length
      ? '<section class="sub-panel"><h3>发起人工核对</h3><div class="chip-grid">' +
        available
          .map((i) => btn(name(i.id), "manualQuote", i.id, "chip-btn"))
          .join("") +
        "</div></section>"
      : "") +
    '<section class="sub-panel"><div class="row"><h3>人工核价记录</h3><small>最近 ' +
    r.history.length +
    " 条</small></div>" +
    (history || '<div class="empty">还没有核对记录</div>') +
    "</section>";
}
