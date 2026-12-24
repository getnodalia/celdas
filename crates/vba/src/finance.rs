//! VBA's own financial functions: `Pmt`, `FV`, `IRR`, `DDB`… Rates and amounts follow the sign
//! convention of Excel's worksheet functions of the same names.

use crate::value::{Result, Value, VbError};

/// How often `Rate` and `IRR` try, and how near is near enough.
const TRIES: usize = 100;
const NEAR: f64 = 1e-10;
/// The most periods a balance is followed over.
const MAX_PERIODS: f64 = 1_000_000.0;

/// The amounts and terms of a loan or an investment.
struct Terms {
    rate: f64,
    periods: f64,
    payment: f64,
    present: f64,
    future: f64,
    /// 1 when payments fall at the start of a period.
    due: f64,
}

impl Terms {
    /// What `present`, the payments and `future` add up to at the end: zero when they agree.
    fn balance(&self) -> f64 {
        if self.rate == 0.0 {
            return self.present + self.payment * self.periods + self.future;
        }
        let growth = (1.0 + self.rate).powf(self.periods);
        self.present * growth + self.payment * (1.0 + self.rate * self.due) * (growth - 1.0) / self.rate + self.future
    }

    fn future_value(&self) -> f64 {
        -Terms { future: 0.0, ..*self }.balance()
    }

    fn present_value(&self) -> f64 {
        if self.rate == 0.0 {
            return -(self.payment * self.periods + self.future);
        }
        -Terms { present: 0.0, ..*self }.balance() / (1.0 + self.rate).powf(self.periods)
    }

    fn level_payment(&self) -> Result<f64> {
        if self.periods == 0.0 {
            return Err(VbError::invalid_call());
        }
        if self.rate == 0.0 {
            return Ok(-(self.present + self.future) / self.periods);
        }
        let growth = (1.0 + self.rate).powf(self.periods);
        Ok(-(self.present * growth + self.future) * self.rate / ((1.0 + self.rate * self.due) * (growth - 1.0)))
    }

    /// The interest in the payment of period `at`.
    fn interest(&self, at: f64) -> Result<f64> {
        if at < 1.0 || at > self.periods {
            return Err(VbError::invalid_call());
        }
        let payment = self.level_payment()?;
        if self.due == 1.0 && at == 1.0 {
            return Ok(0.0);
        }
        let before = Terms { payment, periods: at - 1.0, future: 0.0, ..*self }.future_value();
        Ok(before * self.rate / (1.0 + self.rate * self.due))
    }

    fn count(&self) -> Result<f64> {
        if self.rate == 0.0 {
            return if self.payment == 0.0 { Err(VbError::invalid_call()) } else { Ok(-(self.present + self.future) / self.payment) };
        }
        let level = self.payment * (1.0 + self.rate * self.due) / self.rate;
        let ratio = (level - self.future) / (level + self.present);
        if ratio > 0.0 && self.rate > -1.0 { Ok(ratio.ln() / (1.0 + self.rate).ln()) } else { Err(VbError::invalid_call()) }
    }
}

/// Where `f` is zero, from `guess`, by the secant method.
fn root(guess: f64, f: impl Fn(f64) -> f64) -> Result<f64> {
    let (mut x0, mut x1) = (guess, guess + 0.01);
    let (mut y0, mut y1) = (f(x0), f(x1));
    for _ in 0..TRIES {
        if (x1 - x0).abs() < NEAR || y1 == 0.0 {
            return Ok(x1);
        }
        let step = y1 * (x1 - x0) / (y1 - y0);
        if !step.is_finite() {
            break;
        }
        // A rate of -100 % or less has no meaning.
        let x2 = (x1 - step).max((x1 - 1.0) / 2.0);
        (x0, y0) = (x1, y1);
        (x1, y1) = (x2, f(x2));
    }
    Err(VbError::invalid_call())
}

fn num(v: &[Value], i: usize) -> Result<f64> {
    v.get(i).filter(|x| !matches!(x, Value::Missing)).ok_or_else(|| VbError::new(449, crate::errors::message(449)))?.to_f64()
}

fn num_or(v: &[Value], i: usize, default: f64) -> Result<f64> {
    match v.get(i) {
        None | Some(Value::Missing) => Ok(default),
        Some(x) => x.to_f64(),
    }
}

fn due(v: &[Value], i: usize) -> Result<f64> {
    num_or(v, i, 0.0).map(|n| if n == 0.0 { 0.0 } else { 1.0 })
}

fn flows(v: &[Value], i: usize) -> Result<Vec<f64>> {
    let Some(Value::Array(a)) = v.get(i) else { return Err(VbError::type_mismatch()) };
    let flows = a.borrow().data.iter().map(Value::to_f64).collect::<Result<Vec<_>>>()?;
    if flows.is_empty() { Err(VbError::invalid_call()) } else { Ok(flows) }
}

/// What `flows` are worth one period before the first.
fn net_present(rate: f64, flows: &[f64]) -> f64 {
    flows.iter().rev().fold(0.0, |later, x| (later + x) / (1.0 + rate))
}

fn internal_rate(v: &[Value]) -> Result<f64> {
    let flows = flows(v, 0)?;
    if !flows.iter().any(|x| *x > 0.0) || !flows.iter().any(|x| *x < 0.0) {
        return Err(VbError::invalid_call());
    }
    root(num_or(v, 1, 0.1)?, |r| net_present(r, &flows))
}

fn modified_rate(v: &[Value]) -> Result<f64> {
    let (flows, finance, reinvest) = (flows(v, 0)?, num(v, 1)?, num(v, 2)?);
    let only = |keep: fn(f64) -> bool| flows.iter().map(|x| if keep(*x) { *x } else { 0.0 }).collect::<Vec<_>>();
    let n = flows.len() as f64;
    let earned = -net_present(reinvest, &only(|x| x > 0.0)) * (1.0 + reinvest).powf(n);
    let spent = net_present(finance, &only(|x| x < 0.0)) * (1.0 + finance);
    if spent == 0.0 || n < 2.0 {
        return Err(VbError::new(11, crate::errors::message(11)));
    }
    Ok((earned / spent).powf(1.0 / (n - 1.0)) - 1.0)
}

fn declining(v: &[Value]) -> Result<f64> {
    let (cost, salvage, life, period, factor) = (num(v, 0)?, num(v, 1)?, num(v, 2)?, num(v, 3)?, num_or(v, 4, 2.0)?);
    if cost < 0.0 || salvage < 0.0 || life <= 0.0 || period <= 0.0 || period > life || factor <= 0.0 || life > MAX_PERIODS {
        return Err(VbError::invalid_call());
    }
    let share = (factor / life).min(1.0);
    let written_off = |periods: f64| (cost - cost * (1.0 - share).powf(periods)).min((cost - salvage).max(0.0));
    Ok(if period <= 1.0 { written_off(1.0) } else { written_off(period) - written_off(period - 1.0) })
}

/// The financial function `name`, or `None` when it is not one.
pub(crate) fn call(name: &str, v: &[Value]) -> Option<Result<Value>> {
    let terms = |rate: usize, periods: usize, payment: Option<usize>, present: Option<usize>, future: Option<usize>, at: usize| -> Result<Terms> {
        // The payment is always asked for; an amount that is left out is nothing.
        Ok(Terms {
            rate: num(v, rate)?,
            periods: num(v, periods)?,
            payment: payment.map_or(Ok(0.0), |i| num(v, i))?,
            present: present.map_or(Ok(0.0), |i| num_or(v, i, 0.0))?,
            future: future.map_or(Ok(0.0), |i| num_or(v, i, 0.0))?,
            due: due(v, at)?,
        })
    };
    let r = match name {
        "fv" => terms(0, 1, Some(2), Some(3), None, 4).map(|t| t.future_value()),
        "pv" => terms(0, 1, Some(2), None, Some(3), 4).map(|t| t.present_value()),
        "pmt" => num(v, 2).and_then(|_| terms(0, 1, None, Some(2), Some(3), 4)?.level_payment()),
        // The payment stands where the others have the number of periods.
        "nper" => num(v, 2).and_then(|_| terms(0, 1, Some(1), Some(2), Some(3), 4)?.count()),
        "ipmt" => num(v, 3).and_then(|_| terms(0, 2, None, Some(3), Some(4), 5)?.interest(num(v, 1)?)),
        "ppmt" => num(v, 3).and_then(|_| {
            let t = terms(0, 2, None, Some(3), Some(4), 5)?;
            Ok(t.level_payment()? - t.interest(num(v, 1)?)?)
        }),
        "rate" => rate(v),
        "npv" => num(v, 0).and_then(|r| if r == -1.0 { Err(VbError::invalid_call()) } else { Ok(net_present(r, &flows(v, 1)?)) }),
        "irr" => internal_rate(v),
        "mirr" => modified_rate(v),
        "sln" => match (num(v, 0), num(v, 1), num(v, 2)) {
            (Ok(cost), Ok(salvage), Ok(life)) if life != 0.0 => Ok((cost - salvage) / life),
            (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => Err(e),
            _ => Err(VbError::invalid_call()),
        },
        "syd" => years_digits(v),
        "ddb" => declining(v),
        _ => return None,
    };
    Some(r.and_then(|n| if n.is_finite() { Ok(Value::Double(n)) } else { Err(VbError::overflow()) }))
}

fn rate(v: &[Value]) -> Result<f64> {
    let (periods, payment, present) = (num(v, 0)?, num(v, 1)?, num(v, 2)?);
    let (future, due) = (num_or(v, 3, 0.0)?, due(v, 4)?);
    if periods <= 0.0 {
        return Err(VbError::invalid_call());
    }
    root(num_or(v, 5, 0.1)?, |rate| Terms { rate, periods, payment, present, future, due }.balance())
}

fn years_digits(v: &[Value]) -> Result<f64> {
    let (cost, salvage, life, period) = (num(v, 0)?, num(v, 1)?, num(v, 2)?, num(v, 3)?);
    if life <= 0.0 || period <= 0.0 || period > life || salvage < 0.0 {
        return Err(VbError::invalid_call());
    }
    Ok((cost - salvage) * (life - period + 1.0) * 2.0 / (life * (life + 1.0)))
}
