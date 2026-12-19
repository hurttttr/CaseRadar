"use strict";
function checkSummary(x) {
  const outcome =
    x.buyResult === "一致" && x.steamResult === "一致" && x.synced;
  return (
    '<section class="checkResult"><small>' +
    local(x.checked) +
    " · " +
    x.platform +
    " · 人工单件核算</small><h3>" +
    name(x.item) +
    "</h3><strong>" +
    x.ratio +
    " 折</strong><p>" +
    (x.hit ? "✓ 核对时达到" : "核对时未达到") +
    " " +
    x.target / 1000 +
    " 折目标 · 含费上限 " +
    money(x.ceiling) +
    "</p>" +
    row("买入卖价 + 买费", money(x.ask) + " + " + money(x.fee)) +
    row("含费成本", money(x.cost)) +
    row("Steam 买方支付", money(x.bid)) +
    row("卖方单件净到", money(x.net)) +
    "<small>买入核对 " +
    local(x.buyAt) +
    " · Steam 核对 " +
    local(x.steamAt) +
    "</small><h3>SteamDT 第 " +
    x.run +
    " 轮对照</h3>" +
    '<p class="' +
    (outcome ? "good" : "warn") +
    '">' +
    (outcome
      ? "✓ 双侧原价一致，净到来自手工核实"
      : "仅供手工参考 · 自动净价未验证") +
    "</p>" +
    row(x.platform + " · " + x.buyResult, rawPrice(x.rawBuy?.ask)) +
    row("Steam · " + x.steamResult, rawPrice(x.rawSteam?.bid)) +
    "<small>买入源 " +
    local(x.rawBuy?.at) +
    " · Steam 源 " +
    local(x.rawSteam?.at) +
    (x.synced ? "" : " · 双侧时间缺失或不同步") +
    "</small></section>"
  );
}
function manualQuote(i) {
  const sample = data.source.samples?.find((q) => q.name === i.name);
  const run = sample?.run ?? data.source.run;
  const url =
    "https://steamcommunity.com/market/listings/730/" +
    encodeURIComponent(i.name);
  const fields =
    "<b>" +
    name(i.id) +
    "</b><small>对照 SteamDT 第 " +
    run +
    " 轮 · " +
    local(sample?.sampled ?? data.source.last) +
    "。请打开原平台和 Steam 出售窗口，按当前最高求购价核实一件。缺少求购或净到时请勿提交。</small>" +
    link("Steam 市场", url) +
    select(
      "买入平台",
      "platform",
      option("BUFF", "BUFF") + option("UU", "UU / YOUPIN"),
    ) +
    '<div id="rawReference"></div>' +
    input("买入核对时间 · 上海", "buyAt", dt(current()), "datetime-local") +
    moneyInput("原平台单件在售", "ask") +
    input(
      "单件买费（元，确认免费填 0）",
      "fee",
      "",
      "number",
      'required min="0" step="0.01"',
    ) +
    input("Steam 核对时间 · 上海", "steamAt", dt(current()), "datetime-local") +
    moneyInput("最高求购 · 买方支付", "bid") +
    moneyInput("出售窗口 · 卖方净到", "net") +
    '<label class="check"><input type="checkbox" name="confirmed" required>已核对人民币钱包、对应商品、单件价格与实际费用</label><small>仅保存人工核算和原始对照。不会写入自动行情、覆盖率或触发提醒。</small>';
  form("手工核实净到", fields, "保存并核算", async (v) => {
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
        '<div class="actions">' +
        btn("查看验证记录", "validation") +
        btn("核对其他商品", "source") +
        "</div>",
    );
    $("close").focus();
    return false;
  });
  const field = $("entry").elements.platform;
  field.onchange = () => {
    const raw = observations(i),
      buy = raw.find((q) => q.platform === field.value),
      steam = raw.find((q) => q.platform === "STEAM");
    $("rawReference").innerHTML =
      "<small>原始在售 " +
      rawPrice(buy?.ask) +
      " · " +
      ageLabel(buy) +
      "<br>Steam 原始求购 " +
      rawPrice(steam?.bid) +
      " · " +
      ageLabel(steam) +
      "</small>";
  };
  field.onchange();
}
async function showValidation() {
  show("行情验证", '<div id="validationReport">读取核对记录…</div>');
  const box = $("validationReport");
  const r = await api("validation");
  if (!data || !box.isConnected) return;
  const complete = r.elapsed != null && r.elapsed >= 172800;
  const results = r.rows
    .map((x) => {
      const c = x.checks;
      return (
        '<section class="line"><b>' +
        esc(x.name) +
        " · " +
        x.platform +
        "</b><p>自动双侧 " +
        fraction(x.paired, x.expected) +
        " · 核费 " +
        fraction(x.priced, x.paired) +
        "</p><small>" +
        x.reasons.map((y) => esc(y.label) + " " + y.n + " 轮").join(" · ") +
        "</small><p>人工核对 " +
        c.total +
        " 次 · 买入价一致 " +
        c.buy +
        " · Steam 求购一致 " +
        c.steam +
        "</p><small>双侧同步且一致 " +
        c.both +
        " / 3 次 · 双侧源时间与核对时间均须更新</small></section>"
      );
    })
    .join("");
  const history = r.history
    .map(
      (x) =>
        "<details><summary>" +
        local(x.checked) +
        " · " +
        name(x.item) +
        " / " +
        x.platform +
        " · " +
        x.ratio +
        " 折</summary>" +
        checkSummary(x) +
        "</details>",
    )
    .join("");
  box.innerHTML =
    "<h3>近 48 小时 · " +
    (complete ? "已到观察时长" : "观察时间不足") +
    "</h3><small>" +
    local(r.from) +
    " 至 " +
    local(r.now) +
    " · 上海时间</small><p>自动覆盖按定时轮次统计。人工原价按元对照，达到三次仍需确认单位、费用与钱包，不自动启用提醒。</p>" +
    '<div class="actions">' +
    data.items
      .filter((i) => observations(i).length)
      .map((i) => btn("核对 " + name(i.id), "manualQuote", i.id))
      .join("") +
    "</div>" +
    (results || "<p>暂无自动采样</p>") +
    "<h3>人工核价 · 最近 100 条</h3>" +
    (history
      ? '<button id="exportChecks">导出核对 CSV</button>' + history
      : "<p>还没有核对记录。</p>");
  if ($("exportChecks"))
    $("exportChecks").onclick = () => {
      if (masked && !confirm("导出包含实际金额，继续？")) return;
      saveCsv(
        [
          [
            "核对时间",
            "商品",
            "平台",
            "轮次",
            "买入核对",
            "Steam核对",
            "在售分",
            "买费分",
            "求购分",
            "净到分",
            "折数",
            "原始平台",
            "平台商品ID",
            "原始在售",
            "买入源时间",
            "原始求购",
            "Steam源时间",
            "买入对照",
            "Steam对照",
            "同步",
          ],
          ...r.history.map((x) => [
            reviewTime(x.checked),
            item(x.item).name,
            x.platform,
            x.run,
            reviewTime(x.buyAt),
            reviewTime(x.steamAt),
            x.ask,
            x.fee,
            x.bid,
            x.net,
            x.ratio,
            x.rawBuy?.raw || "",
            x.rawBuy?.platformItemId || "",
            x.rawBuy?.ask || "",
            reviewTime(x.rawBuy?.at),
            x.rawSteam?.bid || "",
            reviewTime(x.rawSteam?.at),
            x.buyResult,
            x.steamResult,
            x.synced ? "是" : "否",
          ]),
        ],
        "price-checks.csv",
      );
    };
}
