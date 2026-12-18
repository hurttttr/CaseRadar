# Generate a synthetic CSV for an isolated test database.
param([string]$Path = "demo.csv")
$now = [DateTimeOffset]::UtcNow.AddMinutes(-1)
$lines = @(
    'market_hash_name,category,platform,currency,ask_fen,bid_fen,buy_fee_fen,net_bid_fen,source_at'
    for ($k=48; $k -ge 0; $k--) {
        $at = $now.AddMinutes(-15*$k).ToString("yyyy-MM-ddTHH:mm:sszzz")
        $ask = 108 + [int][Math]::Round(7 * [Math]::Sin($k / 3))
        "Kilowatt Case,case,BUFF,CNY,$ask,,0,,$at"
        "Kilowatt Case,case,UU,CNY,112,,1,,$at"
        "Kilowatt Case,case,STEAM,CNY,188,184,,160,$at"
        "Paris 2023 Legends Sticker Capsule,capsule,BUFF,CNY,62,,0,,$at"
        "Paris 2023 Legends Sticker Capsule,capsule,STEAM,CNY,97,90,,,$at"
    }
)
$lines | Out-File -LiteralPath $Path -Encoding utf8 -NoClobber
