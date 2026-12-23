//! Predicts an asking price from the other vehicles for sale.
//!
//! This is a Gaussian process on the logarithm of the price. Each trait two
//! vehicles share makes their prices more alike, by an amount fixed below. The
//! result is a regression that borrows from close relatives first, says how
//! unsure it is, and can explain itself trait by trait. See
//! docs/comparison-engine.md for the evidence behind the numbers.
use super::traits::{Condition, Traits};
use std::collections::HashMap;

// How much each trait can move a price, as a share of it. All were tuned on
// fifteen markets and checked on others.
const LEVEL: f64 = 1.;
const GENERATION: f64 = 0.4;
const YEAR: f64 = 0.14;
const YEAR_REACH: f64 = 12.;
const DISTANCE: f64 = 0.08;
const GEARBOX: f64 = 0.3;
const GEARBOX_IN_GENERATION: f64 = 0.15;
const FUEL: f64 = 0.1;
const ENGINE: f64 = 0.5;
const ENGINE_REACH: f64 = 0.1;
const BODY: f64 = 0.05;
const DRIVE: f64 = 0.2;
const ORIGIN: f64 = 0.07;
const SELLER: f64 = 0.2;
const CONDITION: f64 = 0.1;
const WORD: f64 = 0.06;
const AGE: f64 = 0.03;
// What any vehicle loses with distance and age, before the market has a say.
const PER_DISTANCE: f64 = -0.28;
const PER_YEAR: f64 = -0.04;
// Old vehicles stop losing value.
const SETTLED_AGE: f64 = 16.;
// Two identical vehicles still differ by this much.
const NOISE: f64 = 0.07;
// A price far from the rest counts for less. Lower is stricter.
const TAIL: f64 = 4.;
/// Standard deviations to each side of a range that holds 80% of prices.
pub const RANGE: f64 = 1.2816;
// A solve costs the cube of this, so a larger market is valued in overlapping parts.
const WHOLE: usize = 240;
const CORE: usize = 160;
const MARGIN: usize = 40;
const PEERS: usize = 6;

/// The parts of a price that can be explained, in the order of `Parts`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Factor {
    Age,
    Distance,
    Gearbox,
    Engine,
    Body,
    Origin,
    Seller,
    Condition,
    Trim,
}
const FACTORS: [Factor; 9] = [
    Factor::Age,
    Factor::Distance,
    Factor::Gearbox,
    Factor::Engine,
    Factor::Body,
    Factor::Origin,
    Factor::Seller,
    Factor::Condition,
    Factor::Trim,
];
type Parts = [f64; FACTORS.len()];

pub struct Vehicle {
    pub traits: Traits,
    /// The asking price, if other vehicles may be judged by it.
    pub price: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Estimate {
    /// The logarithm of the price, and how unsure it is.
    pub log: f64,
    pub spread: f64,
    /// Vehicles that a buyer would see as alternatives.
    pub similar: Vec<usize>,
    /// How each trait moves the logarithm of the price from the average of
    /// the similar vehicles.
    pub factors: Vec<(Factor, f64)>,
    /// The words behind `Factor::Trim`, with the strongest first.
    pub words: Vec<String>,
    /// The closest vehicles, with the log of each price moved to this vehicle.
    pub peers: Vec<(usize, f64)>,
}

// Distance in the unit that wears a vehicle out. A motorcycle does fewer kilometres.
fn wear(t: &Traits) -> f64 {
    let unit = if t.bike { 4e4 } else { 1e5 };
    t.km.map_or((t.age * 0.12).min(3.), |km| (km / unit).min(4.))
}

struct Point<'a> {
    traits: &'a Traits,
    cc: Option<f64>,
    wear: f64,
    age: f64,
    words: Vec<u64>,
}

impl<'a> Point<'a> {
    fn new(traits: &'a Traits, cc: Option<f64>, ids: &HashMap<&str, usize>) -> Self {
        let mut words = vec![0; ids.len().div_ceil(64)];
        for id in traits.words.iter().filter_map(|w| ids.get(w.as_str())) {
            words[id / 64] |= 1 << (id % 64);
        }
        Self {
            traits,
            cc,
            wear: wear(traits),
            age: traits.age.min(25.) - 10.,
            words,
        }
    }

    fn trend(&self) -> Parts {
        let mut parts = [0.; FACTORS.len()];
        parts[Factor::Age as usize] = PER_YEAR * self.traits.age.min(SETTLED_AGE);
        parts[Factor::Distance as usize] = PER_DISTANCE * self.wear;
        parts
    }

    // How alike two prices are, by trait. An unknown trait is like nothing.
    fn alike(&self, other: &Self) -> Parts {
        fn same<T: PartialEq>(a: &Option<T>, b: &Option<T>, scale: f64) -> f64 {
            if a.is_some() && a == b {
                scale * scale
            } else {
                0.
            }
        }
        let (a, b) = (self.traits, other.traits);
        let era = match (a.era, b.era) {
            (Some(a), Some(b)) => a.shared(b),
            (None, None) => 1.,
            _ => 0.,
        };
        let years = a.year.abs_diff(b.year) as f64;
        let engine = self.cc.zip(other.cc).map_or(0., |(a, b)| {
            let gap = (a / b).ln() / ENGINE_REACH;
            ENGINE * ENGINE * (-gap * gap / 2.).exp()
        });
        let words: u32 = self
            .words
            .iter()
            .zip(&other.words)
            .map(|(a, b)| (a & b).count_ones())
            .sum();
        // Without a word about it, a vehicle is most likely used.
        let used = |t: &Traits| t.condition.unwrap_or(Condition::Used);
        let flag = |same: bool, scale: f64| if same { scale * scale } else { 0. };
        [
            GENERATION * GENERATION * era
                + YEAR * YEAR * (-years / YEAR_REACH).exp()
                + AGE * AGE * self.age * other.age,
            DISTANCE * DISTANCE * (self.wear - 1.) * (other.wear - 1.),
            same(&a.gearbox, &b.gearbox, GEARBOX)
                + era * same(&a.gearbox, &b.gearbox, GEARBOX_IN_GENERATION),
            engine + same(&a.fuel, &b.fuel, FUEL),
            same(&a.body, &b.body, BODY) + flag(a.all_wheels == b.all_wheels, DRIVE),
            same(&a.nz_new, &b.nz_new, ORIGIN),
            same(&a.dealer, &b.dealer, SELLER),
            flag(used(a) == used(b), CONDITION),
            WORD * WORD * f64::from(words),
        ]
    }

    fn covariance(&self, other: &Self) -> f64 {
        LEVEL * LEVEL + self.alike(other).iter().sum::<f64>()
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let ((a4, a), (b4, b)) = (a.as_chunks::<4>(), b.as_chunks::<4>());
    let rest: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    // Four sums at once, which the compiler turns into one vector.
    let lanes = a4.iter().zip(b4).fold([0.; 4], |mut sums, (a, b)| {
        for i in 0..4 {
            sums[i] += a[i] * b[i];
        }
        sums
    });
    rest + lanes.iter().sum::<f64>()
}
fn add(to: &mut [f64], from: &[f64], scale: f64) {
    for (to, from) in to.iter_mut().zip(from) {
        *to += scale * from;
    }
}

// The inverse of a symmetric positive matrix with `noise` added to its diagonal.
fn inverse(k: &[f64], noise: &[f64]) -> Vec<f64> {
    let n = noise.len();
    let mut l = vec![0.; n * n];
    let mut li = vec![0.; n * n];
    for i in 0..n {
        let (done, row) = l.split_at_mut(i * n);
        for j in 0..i {
            let above = &done[j * n..j * n + n];
            row[j] = (k[i * n + j] - dot(&row[..j], &above[..j])) / above[j];
        }
        let pivot = k[i * n + i] + noise[i] - dot(&row[..i], &row[..i]);
        // The noise keeps this well above zero. The floor guards the rounding.
        row[i] = pivot.max(1e-9).sqrt();
        let (done, to) = li.split_at_mut(i * n);
        for j in 0..i {
            add(&mut to[..=j], &done[j * n..=j * n + j], -row[j]);
        }
        to[i] = 1.;
        to[..=i].iter_mut().for_each(|v| *v /= row[i]);
    }
    let mut out = vec![0.; n * n];
    for row in li.chunks_exact(n).enumerate().map(|(i, row)| &row[..=i]) {
        for (i, scale) in row.iter().enumerate() {
            add(&mut out[i * n..=i * n + i], &row[..=i], *scale);
        }
    }
    for i in 0..n {
        for j in 0..i {
            out[j * n + i] = out[i * n + j];
        }
    }
    out
}

fn middle(mut values: Vec<f64>, at: f64) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let index = (values.len() as f64 * at) as usize;
    values
        .get(index.min(values.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.)
}

/// Value every vehicle of one market from the others. A vehicle never counts
/// towards its own estimate.
pub fn value(market: &[Vehicle]) -> Vec<Option<Estimate>> {
    let mut out = vec![None; market.len()];
    let mut order: Vec<usize> = (0..market.len())
        .filter(|&i| !market[i].traits.odd)
        .collect();
    order.sort_by(|&a, &b| {
        let key = |i: usize| (market[i].traits.year, wear(&market[i].traits));
        let ((ya, wa), (yb, wb)) = (key(a), key(b));
        ya.cmp(&yb).then(wa.total_cmp(&wb))
    });
    let priced: Vec<usize> = (0..order.len())
        .filter(|&at| market[order[at]].price.is_some())
        .collect();
    if priced.len() < 2 {
        return out;
    }
    let whole = priced.len() <= WHOLE;
    let core = if whole { WHOLE } else { CORE };
    let blocks = priced.len().div_ceil(core);
    for block in 0..blocks {
        let (from, to) = (block * core, ((block + 1) * core).min(priced.len()));
        let evidence: Vec<usize> = priced
            [from.saturating_sub(MARGIN)..(to + MARGIN).min(priced.len())]
            .iter()
            .map(|&at| order[at])
            .collect();
        // Everything up to the next block's first priced vehicle belongs here.
        let start = if block == 0 { 0 } else { priced[from] };
        let end = priced.get(to).copied().unwrap_or(order.len());
        solve(market, &evidence, &order[start..end], &mut out);
    }
    out
}

fn solve(market: &[Vehicle], evidence: &[usize], targets: &[usize], out: &mut [Option<Estimate>]) {
    let n = evidence.len();
    // A word on a single vehicle says nothing about the others.
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for &i in evidence {
        for word in &market[i].traits.words {
            *counts.entry(word).or_default() += 1;
        }
    }
    let mut vocabulary: Vec<&str> = counts.iter().filter(|c| *c.1 > 1).map(|c| *c.0).collect();
    vocabulary.sort_unstable();
    let ids: HashMap<&str, usize> = vocabulary
        .iter()
        .enumerate()
        .map(|(i, w)| (*w, i))
        .collect();
    // An advert that leaves out the engine size most likely has the usual one.
    let usual = |t: &Traits| {
        let kind = |t: &Traits| (t.era.map(|e| e.index), t.fuel);
        let known: Vec<f64> = evidence
            .iter()
            .map(|&i| &market[i].traits)
            .filter(|other| kind(other) == kind(t))
            .filter_map(|other| other.cc)
            .collect();
        (!known.is_empty()).then(|| middle(known, 0.5))
    };
    let point = |i: usize| {
        let t = &market[i].traits;
        Point::new(t, t.cc.or_else(|| usual(t)), &ids)
    };
    let points: Vec<Point> = evidence.iter().map(|&i| point(i)).collect();

    let mut k = vec![0.; n * n];
    for i in 0..n {
        for j in 0..=i {
            let v = points[i].covariance(&points[j]);
            k[i * n + j] = v;
            k[j * n + i] = v;
        }
    }
    let trend: Vec<f64> = points.iter().map(|p| p.trend().iter().sum()).collect();
    let logs: Vec<f64> = evidence
        .iter()
        .map(|&i| market[i].price.expect("evidence has a price").ln())
        .collect();
    let level = middle(logs.iter().zip(&trend).map(|(y, t)| y - t).collect(), 0.5);
    let rest: Vec<f64> = logs
        .iter()
        .zip(&trend)
        .map(|(y, t)| y - t - level)
        .collect();

    let quiet = NOISE * NOISE;
    let mut noise = vec![quiet; n];
    let mut solved = Vec::new();
    let (mut inv, mut alpha) = (Vec::new(), Vec::new());
    for round in 0..3 {
        inv = inverse(&k, &noise);
        alpha = inv
            .chunks_exact(n)
            .map(|row| dot(row, &rest))
            .collect::<Vec<_>>();
        // The prediction for each vehicle from all the others, in closed form.
        solved = (0..n)
            .map(|i| {
                let v = 1. / inv[i * n + i];
                (alpha[i] * v, (v - noise[i] + quiet).max(1e-6))
            })
            .collect::<Vec<(f64, f64)>>();
        if round < 2 {
            for (noise, (miss, v)) in noise.iter_mut().zip(&solved) {
                *noise = quiet * ((TAIL + miss * miss / v) / (TAIL + 1.)).max(1.);
            }
        }
    }
    // Some markets are looser than the model expects. Widen or narrow every
    // range so that 80% of this market's own prices fall inside.
    let misses = solved
        .iter()
        .map(|(miss, v)| miss.abs() / v.sqrt())
        .collect();
    let q = middle(misses, 0.8) / RANGE;
    let fit = ((n as f64 * q * q + 15.) / (n as f64 + 15.)).sqrt();

    // What each trait adds to each priced vehicle, as the reference for others.
    let explain = |p: &Point, alpha: &[f64]| {
        let mut parts = p.trend();
        for (other, a) in points.iter().zip(alpha) {
            add(&mut parts, &p.alike(other), *a);
        }
        parts
    };
    let reference: Vec<Parts> = points.iter().map(|p| explain(p, &alpha)).collect();
    let place: HashMap<usize, usize> = evidence
        .iter()
        .enumerate()
        .map(|(at, &i)| (i, at))
        .collect();
    for &i in targets {
        let me = place.get(&i).copied();
        let own;
        let p = match me {
            Some(at) => &points[at],
            None => {
                own = point(i);
                &own
            }
        };
        let near: Vec<f64> = points.iter().map(|other| p.covariance(other)).collect();
        // Leave the vehicle itself out of every weight.
        let (log, v, weights) = if let Some(at) = me {
            let (miss, v) = solved[at];
            let mut weights = alpha.clone();
            add(&mut weights, &inv[at * n..at * n + n], -miss);
            weights[at] = 0.;
            (logs[at] - miss, v, weights)
        } else {
            let base = level + p.trend().iter().sum::<f64>();
            let pull: Vec<f64> = inv.chunks_exact(n).map(|row| dot(row, &near)).collect();
            let v = p.covariance(p) - dot(&pull, &near) + quiet;
            (base + dot(&near, &alpha), v.max(1e-6), alpha.clone())
        };

        let mut similar: Vec<usize> = (0..n)
            .filter(|&at| Some(at) != me && p.traits.rivals(points[at].traits))
            .collect();
        // Leave out the other gearbox, and then new among used or used among
        // new, when there is enough without them.
        let gearbox = |t: &Traits, o: &Traits| t.gearbox.is_none() || t.gearbox == o.gearbox;
        let condition =
            |t: &Traits, o: &Traits| t.condition.is_none() || t.condition == o.condition;
        for alike in [gearbox, condition] {
            let same = |&at: &usize| alike(p.traits, points[at].traits);
            if similar.iter().filter(|at| same(at)).count() >= 3 {
                similar.retain(same);
            }
        }
        let mut factors = Vec::new();
        if !similar.is_empty() {
            let mut parts = explain(p, &weights);
            for &at in &similar {
                add(&mut parts, &reference[at], -1. / similar.len() as f64);
            }
            factors = FACTORS.into_iter().zip(parts).collect();
        }
        let gain = |word: &str| {
            ids.get(word).map_or(0., |id| {
                let has = |p: &Point| p.words[id / 64] >> (id % 64) & 1 == 1;
                let with = points.iter().zip(&weights).filter(|(p, _)| has(p));
                WORD * WORD * with.map(|(_, a)| a).sum::<f64>()
            })
        };
        let trim = factors.last().map_or(0., |f: &(Factor, f64)| f.1);
        let mut words: Vec<(f64, &String)> = p
            .traits
            .words
            .iter()
            .filter(|w| !w.starts_with('=') && w.len() > 1)
            .map(|w| (gain(w) * trim.signum(), w))
            .filter(|(gain, _)| *gain > 0.005)
            .collect();
        words.sort_by(|a, b| b.0.total_cmp(&a.0));

        let mut peers: Vec<(f64, usize)> = similar
            .iter()
            .map(|&at| (k[at * n + at] - 2. * near[at], at))
            .collect();
        peers.sort_by(|a, b| a.0.total_cmp(&b.0));
        let fitted = |at: usize| logs[at] - solved[at].0;
        out[i] = Some(Estimate {
            log,
            spread: v.sqrt() * fit,
            similar: similar.iter().map(|&at| evidence[at]).collect(),
            factors,
            words: words.into_iter().take(3).map(|(_, w)| w.clone()).collect(),
            peers: peers
                .into_iter()
                .take(PEERS)
                .map(|(_, at)| (evidence[at], logs[at] + log - fitted(at)))
                .collect(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::traits::Advert;
    use super::*;
    use serde_json::json;

    // A made-up market where every trait has a known worth.
    fn car(i: u64, year: i64, manual: bool, sport: bool) -> (Vehicle, f64) {
        let km = 60_000 + (i * 37_423) % 120_000;
        let era = if year < 1998 { 1.4 } else { 1. };
        let price = 10_000.
            * era
            * (1. - km as f64 / 400_000.)
            * if manual { 1.3 } else { 1. }
            * if sport { 1.15 } else { 1. };
        // Sellers are not exact.
        let ask = price * (1. + ((i * 7) % 11) as f64 / 100. - 0.05);
        let ad = Advert {
            make: "mazda",
            model: "mx-5",
            title: if sport { "Mazda MX-5 VS" } else { "Mazda MX-5" },
            year,
            km: Some(km as i64),
            facts: json!({"gearbox": if manual { "Manual" } else { "Automatic" }}),
            ..Default::default()
        };
        let traits = Traits::read(&ad, 2026.5);
        (
            Vehicle {
                traits,
                price: Some(ask),
            },
            price,
        )
    }
    fn market(n: u64) -> (Vec<Vehicle>, Vec<f64>) {
        (0..n)
            .map(|i| car(i, 1990 + (i as i64 * 5) % 15, i % 3 > 0, i % 4 == 0))
            .unzip()
    }

    #[test]
    fn inverts_a_matrix() {
        let k = [4., 1., 0.5, 1., 3., 0.2, 0.5, 0.2, 2.];
        let inv = inverse(&k, &[0.1; 3]);
        for i in 0..3 {
            for j in 0..3 {
                let v: f64 = (0..3)
                    .map(|m| (k[i * 3 + m] + if i == m { 0.1 } else { 0. }) * inv[m * 3 + j])
                    .sum();
                assert!((v - f64::from(u8::from(i == j))).abs() < 1e-12);
            }
        }
        let long: Vec<f64> = (0..11).map(f64::from).collect();
        assert_eq!(dot(&long, &long), 385.);
    }

    #[test]
    fn estimates_match_each_vehicles_own_worth() {
        let (cars, worth) = market(90);
        let got = value(&cars);
        let miss = |i: usize| (got[i].as_ref().unwrap().log.exp() / worth[i] - 1.).abs();
        let misses: Vec<f64> = (0..cars.len()).map(miss).collect();
        assert!(middle(misses.clone(), 0.5) < 0.04, "{misses:?}");
        assert!(misses.iter().all(|m| *m < 0.2), "{misses:?}");
        let inside = got
            .iter()
            .flatten()
            .zip(&cars)
            .filter(|(e, c)| (c.price.unwrap().ln() - e.log).abs() < RANGE * e.spread);
        assert!((60..=84).contains(&inside.count()));
    }

    #[test]
    fn an_unstated_engine_size_counts_as_the_usual_one() {
        let (mut cars, _) = market(40);
        for car in &mut cars {
            car.traits.cc = Some(1800.);
        }
        let known = value(&cars)[7].clone().unwrap();
        cars[7].traits.cc = None;
        let unstated = value(&cars)[7].clone().unwrap();
        assert!((known.log - unstated.log).abs() < 1e-9);
        assert!((known.spread - unstated.spread).abs() < 1e-9);
    }

    #[test]
    fn a_price_never_changes_its_own_estimate() {
        let (mut cars, _) = market(40);
        let before = value(&cars)[7].clone().unwrap();
        // Without a price it is not evidence, and is valued the other way.
        cars[7].price = None;
        let after = value(&cars)[7].clone().unwrap();
        assert!((before.log - after.log).abs() < 0.03);
        assert_eq!(before.similar, after.similar);
        assert!(before.peers.iter().all(|(i, _)| *i != 7));
    }

    #[test]
    fn one_absurd_price_does_not_move_the_market() {
        let (mut cars, worth) = market(40);
        let near =
            |got: &[Option<Estimate>], i: usize| got[i].as_ref().unwrap().log.exp() / worth[i];
        cars[3].price = Some(90_000.);
        let got = value(&cars);
        assert!((0.85..1.15).contains(&near(&got, 3)));
        for i in (0..40).filter(|i| *i != 3) {
            assert!((0.8..1.25).contains(&near(&got, i)), "{i}");
        }
    }

    #[test]
    fn explains_a_price_with_the_traits_behind_it() {
        let (cars, _) = market(90);
        let got = value(&cars);
        let factor = |i: usize, f: Factor| {
            let e = got[i].as_ref().unwrap();
            e.factors.iter().find(|(g, _)| *g == f).unwrap().1
        };
        let sport = (0..90).find(|i| i % 4 == 0 && i % 3 > 0).unwrap();
        assert!(factor(sport, Factor::Trim) > 0.04);
        assert_eq!(got[sport].as_ref().unwrap().words, ["vs"]);
        let by_km = |i: &usize| cars[*i].traits.km.unwrap() as i64;
        let (least, most) = ((0..90).min_by_key(by_km), (0..90).max_by_key(by_km));
        assert!(factor(least.unwrap(), Factor::Distance) > 0.05);
        assert!(factor(most.unwrap(), Factor::Distance) < -0.05);
    }

    #[test]
    fn similar_vehicles_share_the_gearbox_unless_there_are_too_few() {
        let manuals = |n: u64| {
            let cars: Vec<_> = (0..12).map(|i| car(i, 2001, i < n, false).0).collect();
            value(&cars)[0].clone().unwrap().similar.len()
        };
        assert_eq!(manuals(6), 5);
        assert_eq!(manuals(2), 11);
    }

    #[test]
    fn a_large_market_is_valued_in_parts_without_seams() {
        let (cars, worth) = market(500);
        let got = value(&cars);
        let misses: Vec<f64> = got
            .iter()
            .zip(&worth)
            .map(|(e, w)| (e.as_ref().unwrap().log.exp() / w - 1.).abs())
            .collect();
        assert!(middle(misses.clone(), 0.5) < 0.04);
        assert!(middle(misses, 0.99) < 0.12);
    }

    #[test]
    fn says_nothing_without_other_vehicles() {
        assert!(value(&market(1).0)[0].is_none());
        assert!(value(&[]).is_empty());
    }
}
