# NEPSE features — how to use all of it

Everything the NEPSE page can do: what each tool answers, how the pieces chain into an actual
buy or sell decision, and where the numbers stop being trustworthy.

**The buttons on this page are live.** Every Run button runs the real analysis against your own
holdings and prints the result right here. Nothing in this guide is a screenshot.

Everything below lives in the **Lookup** box on the NEPSE page: pick a kind from the dropdown,
type an argument if it needs one, press **Look up**. Three tick boxes change behaviour —
**Deep signals**, **No loss-taking**, and **Refresh** (bypass the cache).

> **Read this first.** The *descriptive* work — prices, breadth, fundamentals, money flow,
> risk metrics, cost and tax arithmetic — is measured and sound. The *directional* rules
> (which stock will go up) were tested and came out **not distinguishable from luck**.
> Section 14 shows the evidence. Use this to size, cost and control risk; not to pick winners.

---

# Part I — The decision flows

Five workflows, in the order you'd actually use them.

---

## 1. Morning check — is today a day to act at all?

Start with the market, not with a stock. Most days the answer is "do nothing", and knowing that
early saves you from manufacturing a trade.

```run
kind=eod&label=Run today's market read&note=breadth, index move, sector leadership, 9 core questions
```

Read three things and stop:

1. **Breadth** — advancers vs decliners. A broad advance or broad decline is real information;
   a mixed tape is not a signal.
2. **Leadership and dispersion** — which sub-index led and which lagged, and how wide the
   spread was. Note what this is *not*: it will tell you "dispersion present", not "rotation".
   Calling a leadership change requires tracking it across several sessions, and the daily read
   says so rather than overclaiming from one day.
3. **The stance badge** — Constructive / Neutral / Defensive.

**If the stance is Defensive, stop here.** Don't go shopping for entries in a market that is
telling you to wait. That is a decision, and it's the one this screen is for.

---

## 2. Buying — end to end

Six steps. Do them in order; each one can stop the trade, and stopping early is cheap.

### Step 1 — Find a candidate

```run
kind=opportunities&label=Scan the whole universe&note=confluence scan, top 8
```

This is a **research prompt, not a signal** — it surfaces names where several independent reads
agree. Agreement is a reason to look closer, not a reason to buy.

### Step 2 — Check the sector you'd be adding to

```run
kind=risk&label=Check my concentration first&note=your live book, sector weights and beta
```

Your book is currently **39% Commercial Banks**. If the candidate is another bank, the honest
answer is usually no, however good it looks on its own. Concentration is the risk you control
directly; stock picking is the one you don't.

### Step 3 — Read the stock properly

Choose a name from the market-read **Stocks to research** links, or type any ticker in the
small box below. The guide remembers that choice for the following stock, floorsheet and thesis
steps until you choose another one.

```run
kind=stock&arg=selected&label=Read selected stock&note=choose a candidate above or enter a ticker
```

You get SMA 20/50/150/200, Wilder RSI, MACD, 52-week range, fundamentals, relative strength vs
NEPSE, Weinstein stage, Minervini trend template and a CAN SLIM read.

CAN SLIM's **S** (float) isn't available from the data source, so it's reported as unassessed
rather than guessed.

### Step 4 — Check who is actually buying it

Lookup → **Floorsheet**, using the remembered stock (or change it in the box).

```run
kind=floorsheet&arg=selected&label=Broker money flow for selected stock&note=leave the box empty for whole-market flow
```

Concentrated buying across few brokers reads as accumulation; concentrated selling the
opposite. **Caveat that matters:** a broker is not the beneficial owner. One broker buying
heavily is one *account* buying heavily, and you don't know whose.

### Step 5 — Get a plan with a size

Lookup → **Thesis**, using the remembered stock. This is the step people skip, and the one that matters most.

```run
kind=thesis&arg=selected&label=Build a plan for selected stock&note=entry, stop, target, tranches, reward:risk after costs
```

You get entry, a stop at the SMA cluster, a target, tranches, and reward:risk **after costs**.

Sizing follows the stop, not the budget:

```
stop 98:  600 sh  exposure 60,000  loss if stopped  1,200  (capped by budget)
stop 90:  600 sh  exposure 60,000  loss if stopped  6,000
stop 80:  300 sh  exposure 30,000  loss if stopped  6,000
stop 70:  200 sh  exposure 20,000  loss if stopped  6,000
```

A wider stop buys **fewer** shares, so being wrong costs the same 10% of budget either way.
This is the single highest-value habit here, and it's pure arithmetic — no prediction involved.

### Step 6 — Know your breakeven before you buy

Use **🎯 Target price & sale profit** on the NEPSE page. Enter the purchase price and a target
net profit; it returns the exact sale price that clears all fees and CGT.

**If the required move looks implausible, the position is too small.** Flat DP charges dominate
small trades — that's the calculator telling you the trade isn't worth doing.

### After you buy

Record it under **➕ Record transaction** (buy / sell / bonus / dividend). Everything downstream
— P/L, breakeven, CGT holding period, risk metrics — reads from these records, so an unrecorded
trade silently corrupts every later answer.

---

## 3. Selling — end to end

### Step 1 — Ask what should go

```run
kind=trim&label=What should I sell?&note=four buckets: book, drop, cut, hold-for-breakeven
```

| Bucket | Meaning |
|---|---|
| **BOOK** | Overbought (Wilder RSI ≥ 70) and above cost — take profit |
| **DROP** | Clutter under 1% of book — costs more attention than it's worth |
| **CUT** | Down 15% and below SMA50 — thesis broken |
| **HOLD-breakeven** | Underwater; wait for a true breakeven rather than realising a loss |

### Step 2 — If you don't want to realise losses

Tick **No loss-taking** before looking up.

```run
kind=trim&noloss=1&label=Run trim in no-loss mode&note=quotes a true post-cost breakeven per holding
```

**No loss-taking now tells the truth.** It used to name your raw cost price as "breakeven" — an
exit that still loses the round trip. It now solves for the price where the whole trade nets
zero after commission, SEBON, NEPSE fee, DP charges and CGT:

```
cost price      NPR 9,000.00   <- what it used to call breakeven
true breakeven  NPR 9,151.30
selling at the old figure: -NPR 79.60 on a 1-share position
```

**Put the breakeven number in your limit order.** That's the whole point of the mode.

### Step 3 — Check the tax line before you confirm

365 days is the boundary: **5% → 3.75%**. Exactly 365 days is *still short term*.

On a NPR 100,000 gain that's NPR 1,250 for waiting one more day. If you're within a week of the
line, wait — unless the reason for selling is that the thesis broke, in which case tax is the
wrong thing to optimise.

### Step 4 — Redeploy deliberately

```run
kind=rebalance&noloss=1&label=Trim + where to redeploy&note=net proceeds, not gross
```

**Rebalance** adds concentration maths: how much of the top sector to sell and what the **net**
proceeds actually are. It previously summed gross market value, which overstated available
capital by every fee you were about to pay.

---

## 4. The monthly review

Once a month, after the top-up lands, run the plan:

```run
kind=monthly&arg=0 ADBL NIBLSF NMBSBF&label=This month's plan&note=ADBL (fixed SIP) and the two funds stay outside the plan
```

What it does, and why:

1. **Buys 2 stocks** in the sectors you hold least. In each sector it picks from the top third
   by cash dividend yield, and tops up a stock you already hold before adding a new one.
   Owning the top third by yield beat random picks from every start date since 2017. Picking
   the single highest yield did not do reliably better, which is why a BUY with a P/E above 30
   says "check: one-off dividend?".
2. **Keeps the book to 12 stocks.** Above 12 it buys no new names, and sells the weakest
   holding once it nets at least +5% after fees and tax, at most one a month.
3. **Never sells at a loss.** The other sells are a weak holding at +50% net, or the part of a
   stock above its cap at +5% net. Everything else is a HOLD with its breakeven price.
4. **Expect to beat the market by a few points, with bad years.** Replayed from 2017 with
   NPR 30,000 a month, this rule earned 19.6% a year, against 11.4% for owning every liquid
   stock equally and 7.0% for the index. It came out ahead in every start year tried
   (2017, 2019, 2021, 2023, 2025), by 3.5 to 4 points a year, but lost money in 2025–26 too.
   Delisted stocks are missing from the history, so the real edge is likely smaller. A BUY is
   an allocation, not a forecast.

The plan places your investable cash (Settings) plus the **New money** beside the button. Put this month's top-up there only if you haven't already added it to investable cash, or it counts twice. Recording a buy takes it out of cash, so whatever isn't spent carries into next month. Record the buys you place in
Settings → Transactions so next month's plan sees them.

To check point 4 yourself, replay the rule over the stored prices:

```run
kind=monthly_backtest&arg=30000&label=Backtest this plan&note=~1–2 min · runs the same plan code each month since 2017, beside equal weight, random picks and the index
```

For another top-up or window, pick **Plan backtest** in the NEPSE page's Lookup box and type
`top-up [from] [to]`, e.g. `30000 2021-01-12`.

---

## 5. Staying honest

Once in a while, run the thing that argues against the tool:

```run
kind=backtest&arg=combined 2022-01-01 2024-12-31&label=Backtest the built-in rules&note=~30s — replays the window, then 25 random-baseline runs
```

The verdict is a banner, not a footnote. If you ever catch yourself trying windows until one
looks good, that is precisely the behaviour the deflated Sharpe exists to catch — and it will.

---

# Part II — Every tool, one by one

---

## 6. The NEPSE page, block by block

| Block | What it's for |
|---|---|
| **Today** | Index banner, confidence badges, the collapsed 9-question market read |
| **🔔 Alerts** | Hidden until a price alert triggers |
| **📊 Portfolio performance** | Valuation, P/L, day change |
| **🥧 Portfolio allocation** | Weight per holding |
| **🏦 Sector allocation** | The concentration check — your 39% lives here |
| **📐 Fundamentals** | EPS, P/E, book value across holdings and watchlist |
| **📉 NEPSE Index — history** | Index series over time |
| **💵 Investable cash** | Cash available to deploy |
| **➕ Record transaction** | Buy / sell / bonus / dividend — feeds everything else |
| **🎯 Target price & sale profit** | Target → required sale price, all-in |
| **💬 Ask MIH** | A natural-language question answered over the live market context |
| **📋 Daily Brief** | Narrative summary of the day |
| **🔎 Lookup** | The front door to every report below |
| **📚 Guide** | This page |

**Lookup options and their arguments:**

| Lookup | Argument | Notes |
|---|---|---|
| Daily (EOD) | blank | today's market |
| Weekly (EOW) | blank | index stats genuinely weekly |
| Monthly (EOM) | blank | **the daily report relabelled** — no monthly aggregation exists |
| Stock | ticker | full technical + fundamental read |
| Sector | sector name | e.g. `Commercial Banks` |
| Opportunities | blank | confluence scan |
| Floorsheet | ticker, or blank | broker money flow; blank = whole market |
| Portfolio | blank | tick **Deep signals** for per-holding structure |
| Risk | blank | measured risk metrics per holding |
| Trim | blank | tick **No loss-taking** for true breakevens |
| Rebalance | blank | trim + concentration + net redeployable capital |
| Thesis | ticker | risk-sized trade plan |
| Backtest (+ validation) | `signal from to`, or blank | ~30s, always validated |
| Price history | blank | data coverage and defects |

Tick **Refresh** on any of them to bypass the cache and re-run against live data.

---

## 7. Daily and weekly reads

```run
kind=eow&label=Run the weekly read&note=index stats are weekly; sector/stock reads use the latest session
```

**What to trust.** Breadth, index moves, and today's sector leadership and dispersion are
measured.

**Rotation is a question, not an answer.** The daily read asks "is sector rotation occurring?"
and normally replies *dispersion present* — meaning the sectors moved apart today, which is not
the same as leadership changing hands. Treat a rotation call as unavailable unless it says
otherwise.

**What not to.** **Monthly is the daily report with a different label** — there is no monthly
aggregation behind it. Weekly's index stats are genuinely weekly, but its sector and stock reads
use the latest session as a proxy. The daily read's "what changed?" question always answers
*unavailable*.

---

## 8. One stock, one sector

```run
kind=sector&arg=Commercial Banks&label=Read the Commercial Banks sector&note=sub-index, leaders, versus market
```

**RSI is Wilder's**, not a plain 14-day mean. The old version disagreed with every charting
package by several points on a trending series — and it gates the profit-booking rule, so the
fix changes which days that rule fires on.

---

## 9. Money flow

```run
kind=floorsheet&label=Whole-market money flow&note=leave the argument empty for market-wide broker flow
```

Broker-level concentration: whether buying is concentrated (accumulation) or selling is.
**A broker is not the beneficial owner** — this tells you about accounts, not people.

---

## 10. Your portfolio

**Portfolio** gives valuation, P/L and sector allocation; tick **Deep signals** to add
per-holding structure tags. **Risk** measures, per holding, from stored history:

| Metric | Reading |
|---|---|
| Annualised volatility | How much it moves, on 240 NEPSE sessions — not 252 |
| Max drawdown | Deepest peak-to-trough fall in the window |
| Sharpe / Sortino | Return per unit of risk; Sortino ignores upside moves |
| Beta vs NEPSE | 1.0 tracks the index, above amplifies it |
| Correlation | How reliably it follows the index |
| ATR | Typical session range, gaps included |

Metrics come back **blank rather than guessed** when history is too short. All blank means the
price history needs a top-up (section 12).

---

## 11. Trimming, rebalancing, and the trade plan

Covered as workflows in sections 2 and 3 — **Trim**, **Rebalance** and **Thesis** in the Lookup
box, with **No loss-taking** where you want true breakevens.

---

## 12. Price history

Ten years of daily prices are kept rather than refetched and discarded.

```run
kind=history&label=Check the price history&note=coverage, thin symbols, pending re-fetches
```

```
477,216 rows | 419 symbols | 2015-12-03 to 2026-07-19
2,452 trading sessions
241 symbol(s) cover under half the sessions — too thin for a long backtest window
```

**It reports what is wrong, not just a row count.** Only ~178 symbols have enough history for a
decade-long test.

**Why this matters beyond backtesting.** Portfolio **Deep signals** used to refetch 400 sessions
per holding at a rate limit — about 40 seconds for 20 names, every run. It now reads what's
already stored.

**Re-basing protection.** When a bonus or rights issue lands, the data provider re-scales the
whole series. Writing that on top of stored rows would leave half your history on one scale and
half on another — every return spanning the seam silently wrong. A uniform re-scale is detected,
the mixed write refused, and the symbol queued for a clean re-fetch.

---

## 13. Backtesting

Lookup → **Backtest (+ validation)**. The argument box takes `signal from to`, for example
`trend 2022-01-01 2024-12-31`. Leave it blank for the combined signal over three years.

Signals: `trend`, `mean_reversion`, `low_vol`, `combined` — **the dashboard's own rules**, not an
imported strategy. The point is to test the thresholds already baked into Trim and the
confluence scan.

Each day runs in a fixed order that makes the result lookahead-free:

1. fill yesterday's signals at **today's open**
2. check exits
3. record end-of-day value
4. generate tomorrow's signals from data up to today

Fills are clamped to NEPSE's ±10% band, holding periods count trading sessions (not calendar
days), and both legs pay full costs including CGT.

---

## 14. Validating a backtest — do not skip this

A backtest on its own proves nothing. Try enough configurations and one looks excellent by
chance. Every run from the Lookup box therefore **always** includes the checks that argue
against believing it:

| Check | Question |
|---|---|
| Deflated Sharpe | Is this just the best of N tries? |
| Random baseline | Does it beat random picks on the same universe and costs? |
| Buy-and-hold | Does it beat doing nothing? |
| Walk-forward | Did it work in more than one regime? |

### What it says about the current rules

```
combined | 2022-01-01 to 2024-12-31 | 701 sessions
  return -29.6%   Sharpe -0.582   max drawdown -44.98%
  deflated Sharpe 0.021  (corrected for 4 configurations tried)
  vs buy-and-hold NEPSE -0.3%  -> excess -29.3%
  random baseline 32.0th percentile of 25 runs
  walk-forward    profitable in 1/4 windows
  VERDICT: do not trade this
```

### The same rules over a different window

```
combined | 2023-01-01 to 2024-12-31 | 459 sessions
  return +26.6%   Sharpe 0.606   probabilistic Sharpe 0.801
  deflated Sharpe 0.418  (corrected for 4 configurations tried)
  vs buy-and-hold NEPSE +25.9%  -> excess +0.7%
  random baseline 84.0th percentile of 25 runs
  walk-forward    profitable in 2/2 windows
  VERDICT: not distinguishable from luck
```

Same rules, same costs — +26.6% instead of −29.6%, 84th percentile instead of 32nd.
**Neither number is the truth about the strategy.** The deflated Sharpe is the line to read: at
0.418 it is still well under the 0.90 bar, so even the flattering window does not clear it.

- A return quoted without its window is meaningless. If someone shows you one, ask.
- Beating buy-and-hold by 0.7 points while taking concentrated single-stock risk is not an edge.

Run all four signals over the same window and watch the ranking reshuffle:

```run
kind=backtest&arg=trend 2023-01-01 2024-06-30&label=Backtest the trend signal&note=then try mean_reversion and low_vol in the Lookup box
```

---

## 15. Costs and tax

One schedule, shared by every report and the calculator so they cannot drift:

| Charge | Rate |
|---|---|
| Broker commission | 0.36% / 0.33% / 0.31% / 0.27% / 0.24% by slab, min NPR 10 |
| SEBON | 0.015% of turnover |
| NEPSE fee | 20% **of the broker commission** |
| DP charge | NPR 25 per transaction |
| DP name transfer | NPR 5 per scrip, **sell side only** |
| Capital gains tax | 5% up to 365 days, 3.75% beyond |

Rates carry an as-of date of **2026-09-20**, and CGT can be overridden per holding in the
calculator when a contract note says otherwise.

**CGT moves often.** Recently: 7.5%/5%, then 10%/7.5%, now 5%/3.75%. Because it moves, the
calculator and the reports are checked against each other across the 365-day boundary —
including exactly 365 days, which is **still short term**.

---

## 16. Where the numbers stop

Stated plainly, because a tool that hides its limits is worse than one that has them:

- **No slippage.** Fills assume you get the open within the band. Thin names will not fill there.
- **No lot sizes.** Odd-lot rules are not modelled.
- **Settlement is not modelled.** Cash is credited immediately in backtests.
- **Survivorship bias.** The universe is today's listed symbols; delisted names are absent, so
  historical results are flattered.
- **Only ~178 symbols** have a decade of history. A long backtest quietly uses a subset.
- **Walk-forward replays fixed parameters** per window. It answers "did this work in more than
  one regime?", not "would I have found this at the time?".
- **Bonus/rights adjustment comes from the data provider**, not from us. Re-bases are detected;
  adjustments are not computed here.
- **Monthly is the daily report.** No monthly aggregation exists behind it.
- **A broker is not a beneficial owner.** Floorsheet tells you about accounts, not people.
- **Seasonality is unmeasured.** Ten years of history makes it testable; nothing has tested it.
- **Sector rotation is not reported.** The daily read measures today's leadership and
  dispersion; the multi-session sector index history needed to call an actual rotation is not
  available, so that question answers *dispersion present* rather than guessing.

---

## The one-line version

**Use it to size, cost and control risk. Don't use it to pick winners — it measured itself and
said it can't.**

### Explore the traded market

The NEPSE page lists companies that traded in the stored source session. Search by symbol or name, select a sector tile, or sort the company table. Tiles show traded-equity counts and the median company move; they are not the official sector index return. The move distribution omits raw changes outside ±10%, which can reflect corporate actions. The breadth history shows up to 20 distinct source sessions and covers a wider set of securities than the company table. Each block gives the source session and fetch time. An unavailable date is labelled as such.

Opening **Target price & sale profit** also loads each holding's daily high and low. It shows exchange buy and sell order depth only while the exchange reports open. Both lists run from highest to lowest price. These are orders, not completed sales. A range from an earlier session is labelled with its own date. Use **Retry market facts** if the source fails; calculator inputs stay in place.
