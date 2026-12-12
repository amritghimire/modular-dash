"""NEPSE transaction costs and capital gains tax.

Every charge on a NEPSE equity trade, in one place. Before this existed MIH quoted
``cost_price`` as a "breakeven", which is wrong by the round trip — selling there realises a
loss of roughly 0.8%.

The schedule is the union of two sources that each had gaps:

* ``static/nepse-targets.js`` in the dashboard — broker slabs, SEBON, DP, and CGT rates,
  kept in step with this module so the calculator and the engine cannot disagree.
* ``validation/transaction_costs.py`` in the NEPSE Quant Terminal — added the NEPSE fee
  (charged as a share of the broker commission, not of turnover) and the sell-side DP name
  transfer, both missing from ours.

Where the two disagreed on CGT the dashboard's rates win: they carry a recent verification
date. Rates are constants on :class:`FeeSchedule` with an as-of date so they can be checked,
and overridden without editing call sites.
"""

from __future__ import annotations

import math
from dataclasses import dataclass, replace
from datetime import date, datetime
from typing import Optional

RATES_AS_OF = "2026-09-20"

#: ``(upper_bound_inclusive, rate)`` on trade value. The last band has no upper bound.
BROKER_SLABS: tuple[tuple[float, float], ...] = (
    (50_000.0, 0.0036),
    (500_000.0, 0.0033),
    (2_000_000.0, 0.0031),
    (10_000_000.0, 0.0027),
    (float("inf"), 0.0024),
)

MIN_BROKER_COMMISSION = 10.0
SEBON_RATE = 0.00015
#: Levied as a share of the broker commission, not of turnover.
NEPSE_FEE_ON_COMMISSION = 0.20
DP_CHARGE = 25.0
#: Sell side only, per scrip.
DP_NAME_TRANSFER = 5.0

# Nepal has moved these three times in recent memory: 7.5%/5%, then 10%/7.5%, now 5%/3.75%.
# That volatility is the reason they are named constants carrying `RATES_AS_OF` rather than
# numbers inlined at call sites — and why `FeeSchedule.with_rates` exists.
CGT_SHORT_TERM = 0.05
CGT_LONG_TERM = 0.0375
#: Calendar days the position must be held *beyond* for the long-term rate to apply. Exactly
#: 365 days is still short term — the dashboard calculator has always drawn the line there,
#: and the two must agree or the same sale is taxed differently depending on which one you ask.
CGT_LONG_TERM_DAYS = 365


@dataclass(frozen=True)
class FeeSchedule:
    """A complete set of rates. Defaults are the current NEPSE schedule."""

    broker_slabs: tuple[tuple[float, float], ...] = BROKER_SLABS
    min_broker_commission: float = MIN_BROKER_COMMISSION
    sebon_rate: float = SEBON_RATE
    nepse_fee_on_commission: float = NEPSE_FEE_ON_COMMISSION
    dp_charge: float = DP_CHARGE
    dp_name_transfer: float = DP_NAME_TRANSFER
    cgt_short_term: float = CGT_SHORT_TERM
    cgt_long_term: float = CGT_LONG_TERM
    cgt_long_term_days: int = CGT_LONG_TERM_DAYS
    rates_as_of: str = RATES_AS_OF

    def with_rates(self, **overrides) -> "FeeSchedule":
        return replace(self, **overrides)


DEFAULT_SCHEDULE = FeeSchedule()


@dataclass(frozen=True)
class Charges:
    """The breakdown of one leg, so a total can always be explained."""

    broker: float
    sebon: float
    nepse: float
    dp: float
    name_transfer: float

    @property
    def total(self) -> float:
        return self.broker + self.sebon + self.nepse + self.dp + self.name_transfer

    def as_dict(self) -> dict:
        return {
            "broker": round(self.broker, 2),
            "sebon": round(self.sebon, 2),
            "nepse": round(self.nepse, 2),
            "dp": round(self.dp, 2),
            "name_transfer": round(self.name_transfer, 2),
            "total": round(self.total, 2),
        }


def broker_commission(amount: float, schedule: FeeSchedule = DEFAULT_SCHEDULE) -> float:
    """Tiered commission on trade value, never below the floor."""
    if amount <= 0:
        return 0.0
    rate = next(rate for limit, rate in schedule.broker_slabs if amount <= limit)
    return max(schedule.min_broker_commission, amount * rate)


def charges(
    amount: float,
    *,
    is_sell: bool = False,
    include_dp: bool = True,
    schedule: FeeSchedule = DEFAULT_SCHEDULE,
) -> Charges:
    """Every charge on one leg of a trade, excluding capital gains tax."""
    if amount <= 0:
        return Charges(0.0, 0.0, 0.0, 0.0, 0.0)
    commission = broker_commission(amount, schedule)
    return Charges(
        broker=commission,
        sebon=amount * schedule.sebon_rate,
        nepse=commission * schedule.nepse_fee_on_commission,
        dp=schedule.dp_charge if include_dp else 0.0,
        name_transfer=schedule.dp_name_transfer if (is_sell and include_dp) else 0.0,
    )


def buy_cost(
    price: float,
    quantity: float,
    *,
    include_dp: bool = True,
    schedule: FeeSchedule = DEFAULT_SCHEDULE,
) -> dict:
    """Total outlay to acquire ``quantity`` at ``price``."""
    amount = price * quantity
    fees = charges(amount, is_sell=False, include_dp=include_dp, schedule=schedule)
    return {
        "amount": round(amount, 2),
        "fees": fees.as_dict(),
        "total_cost": round(amount + fees.total, 2),
        "cost_per_share": round((amount + fees.total) / quantity, 4) if quantity else 0.0,
    }


def _calendar_days(buy_date: Optional[object], sell_date: Optional[object]) -> Optional[int]:
    """Calendar days between two dates. The 365-day CGT line is a calendar test."""
    parsed = []
    for value in (buy_date, sell_date):
        if value is None:
            return None
        if isinstance(value, datetime):
            parsed.append(value.date())
        elif isinstance(value, date):
            parsed.append(value)
        else:
            try:
                parsed.append(datetime.fromisoformat(str(value)[:10]).date())
            except ValueError:
                return None
    delta = (parsed[1] - parsed[0]).days
    return delta if delta >= 0 else None


def capital_gains_tax(
    gross_gain: float,
    holding_days: Optional[int],
    schedule: FeeSchedule = DEFAULT_SCHEDULE,
) -> float:
    """CGT on a positive gain only. An unknown holding period is taxed at the higher rate."""
    if gross_gain <= 0:
        return 0.0
    long_term = holding_days is not None and holding_days > schedule.cgt_long_term_days
    rate = schedule.cgt_long_term if long_term else schedule.cgt_short_term
    return gross_gain * rate


def sell_proceeds(
    price: float,
    quantity: float,
    *,
    cost_price: Optional[float] = None,
    holding_days: Optional[int] = None,
    buy_date: Optional[object] = None,
    sell_date: Optional[object] = None,
    include_dp: bool = True,
    schedule: FeeSchedule = DEFAULT_SCHEDULE,
) -> dict:
    """What actually lands in the account after selling, and the realised P/L.

    ``cost_price`` is the per-share acquisition price. When it is given the buy-side fees are
    reconstructed too, so ``net_pl`` is the true round-trip result rather than a gross figure.
    """
    amount = price * quantity
    fees = charges(amount, is_sell=True, include_dp=include_dp, schedule=schedule)

    if holding_days is None:
        holding_days = _calendar_days(buy_date, sell_date)

    gross_gain = (price - cost_price) * quantity if cost_price is not None else 0.0
    tax = capital_gains_tax(gross_gain, holding_days, schedule)

    buy_fees = 0.0
    if cost_price is not None:
        buy_fees = charges(
            cost_price * quantity, is_sell=False, include_dp=include_dp, schedule=schedule
        ).total

    net = amount - fees.total - tax
    return {
        "amount": round(amount, 2),
        "fees": fees.as_dict(),
        "cgt": round(tax, 2),
        "holding_days": holding_days,
        "net_proceeds": round(net, 2),
        "gross_pl": round(gross_gain, 2) if cost_price is not None else None,
        "net_pl": round(net - (cost_price * quantity + buy_fees), 2)
        if cost_price is not None
        else None,
    }


def breakeven_price(
    cost_price: float,
    quantity: float,
    *,
    holding_days: Optional[int] = None,
    include_dp: bool = True,
    received: float = 0.0,
    schedule: FeeSchedule = DEFAULT_SCHEDULE,
    tolerance: float = 0.0001,
    max_iterations: int = 60,
) -> float:
    """The sale price at which the round trip nets exactly zero.

    ``received`` is cash already paid back on the position (dividends after tax). It lowers
    the target without touching CGT, which is charged on the price gain alone.

    Solved by bisection rather than algebra: the broker slab is a step function of trade value
    and CGT only applies above cost, so the relationship is piecewise and not worth inverting
    by hand. Converges in well under the iteration cap for any realistic price.
    """
    if cost_price <= 0 or quantity <= 0:
        return 0.0

    buy_total = cost_price * quantity + charges(
        cost_price * quantity, is_sell=False, include_dp=include_dp, schedule=schedule
    ).total - received
    if buy_total <= 0:
        return 0.0

    def shortfall(sale_price: float) -> float:
        result = sell_proceeds(
            sale_price,
            quantity,
            cost_price=cost_price,
            holding_days=holding_days,
            include_dp=include_dp,
            schedule=schedule,
        )
        return result["net_proceeds"] - buy_total

    low, high = (cost_price if received <= 0 else 0.0), cost_price * 2.0
    for _ in range(max_iterations):
        if shortfall(high) >= 0:
            break
        high *= 2.0
    else:
        return high

    for _ in range(max_iterations):
        mid = (low + high) / 2.0
        if shortfall(mid) >= 0:
            high = mid
        else:
            low = mid
        if high - low < tolerance:
            break
    # Round *up* to the paisa. Rounding to nearest could land a hair below true breakeven,
    # which in a mode whose whole purpose is not realising a loss is the wrong direction.
    return math.ceil(high * 100.0) / 100.0


def round_trip_cost_pct(
    price: float,
    quantity: float,
    *,
    include_dp: bool = True,
    schedule: FeeSchedule = DEFAULT_SCHEDULE,
) -> float:
    """Buy plus sell charges as a percentage of trade value, before any tax."""
    amount = price * quantity
    if amount <= 0:
        return 0.0
    both = (
        charges(amount, is_sell=False, include_dp=include_dp, schedule=schedule).total
        + charges(amount, is_sell=True, include_dp=include_dp, schedule=schedule).total
    )
    return both / amount * 100.0


def schedule_summary(schedule: FeeSchedule = DEFAULT_SCHEDULE) -> dict:
    """The rates in force, so a report can show what it charged."""
    return {
        "rates_as_of": schedule.rates_as_of,
        "broker_slabs": [
            {"up_to": None if limit == float("inf") else limit, "rate_pct": rate * 100}
            for limit, rate in schedule.broker_slabs
        ],
        "min_broker_commission": schedule.min_broker_commission,
        "sebon_pct": schedule.sebon_rate * 100,
        "nepse_fee_pct_of_commission": schedule.nepse_fee_on_commission * 100,
        "dp_charge": schedule.dp_charge,
        "dp_name_transfer_on_sell": schedule.dp_name_transfer,
        "cgt_short_term_pct": schedule.cgt_short_term * 100,
        "cgt_long_term_pct": schedule.cgt_long_term * 100,
        "cgt_long_term_days": schedule.cgt_long_term_days,
    }
