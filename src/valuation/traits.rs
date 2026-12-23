//! What a buyer would notice about a vehicle, read from its advert.
use crate::{V, vehicle};
use std::collections::BTreeSet;
use std::sync::OnceLock;

struct Generation {
    name: &'static str,
    // None for a line sold alongside the others, known only by its words.
    year: Option<i64>,
    words: Vec<String>,
}

/// Models that are one market, with the generations buyers tell apart.
pub struct Family {
    make: &'static str,
    models: Vec<&'static str>,
    generations: Vec<Generation>,
}

fn families() -> &'static [Family] {
    static FAMILIES: OnceLock<Vec<Family>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        include_str!("generations.txt")
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| parse(line).unwrap_or_else(|| panic!("Check generations.txt: {line}")))
            .collect()
    })
}

fn parse(line: &'static str) -> Option<Family> {
    let (names, rest) = line.split_once(": ")?;
    let mut names = names.split(' ');
    Some(Family {
        make: names.next()?,
        models: names.collect(),
        generations: rest
            .split(", ")
            .map(|part| {
                if let Some((name, words)) = part.split_once('=') {
                    let words = words.split('/').map(str::to_owned).collect();
                    return Some(Generation {
                        name,
                        year: None,
                        words,
                    });
                }
                let (name, year) = part.rsplit_once(' ')?;
                Some(Generation {
                    name,
                    year: Some(year.parse().ok()?),
                    words: name.split('/').map(str::to_lowercase).collect(),
                })
            })
            .collect::<Option<_>>()?,
    })
}

fn fits(pattern: &str, model: &str) -> bool {
    if let Some(start) = pattern.strip_suffix('*') {
        model.starts_with(start)
    } else if let Some(start) = pattern.strip_suffix('#') {
        model
            .strip_prefix(start)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    } else {
        pattern == model
    }
}

impl Family {
    /// `make` and `model` are canonical. Motorcycles have no families.
    pub fn of(bike: bool, make: &str, model: &str) -> Option<&'static Self> {
        if bike {
            return None;
        }
        let (make, model) = (make.to_ascii_lowercase(), model.to_ascii_lowercase());
        families()
            .iter()
            .find(|f| f.make == make && f.models.iter().any(|m| fits(m, &model)))
    }

    fn generation(&self, year: i64, words: &BTreeSet<String>) -> Option<Era> {
        let says = |g: &Generation| {
            g.words.iter().any(|name| {
                words.iter().any(|w| {
                    // Sellers add a revision or an engine code: NC2, E46.5.
                    w == name
                        || (name.len() > 1
                            && g.year.is_some()
                            && w.strip_prefix(name.as_str())
                                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())))
                })
            })
        };
        let all = &self.generations;
        if let Some(index) = all.iter().position(|g| g.year.is_none() && says(g)) {
            return Some(Era { index, sure: true });
        }
        let dated = all.iter().enumerate().rev();
        let index = dated
            .filter_map(|(i, g)| Some((i, g.year?)))
            .find(|(_, from)| *from <= year)?
            .0;
        // The words settle a changeover, give or take a year for a late sale.
        // Elsewhere they can only agree, since "Mk5 wheels" on a Mk7 says
        // nothing about the car.
        let near = |i: usize| all[i].year.is_some_and(|from| from.abs_diff(year) <= 1);
        if index > 0 && near(index) && says(&all[index - 1]) && !says(&all[index]) {
            return Some(Era {
                index: index - 1,
                sure: true,
            });
        }
        if index + 1 < all.len() && near(index + 1) && says(&all[index + 1]) {
            return Some(Era {
                index: index + 1,
                sure: true,
            });
        }
        let changeover = index > 0 && all[index].year == Some(year);
        Some(Era {
            index,
            sure: !changeover || says(&all[index]),
        })
    }
}

/// A generation, by its place in the family. When it is not `sure`, the vehicle
/// may belong to the one before as well.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Era {
    pub index: usize,
    pub sure: bool,
}
impl Era {
    /// How far two vehicles share a generation, from 0 to 1. This is a product
    /// of unit vectors, which keeps the model's matrix solvable.
    pub fn shared(self, other: Self) -> f64 {
        let (near, far) = (self.index.abs_diff(other.index), self.sure && other.sure);
        match (near, self.sure, other.sure) {
            (0, a, b) if a == b => 1.,
            (0, ..) => std::f64::consts::FRAC_1_SQRT_2,
            (1, ..) if !far => {
                let (newer, older) = if self.index > other.index {
                    (self, other)
                } else {
                    (other, self)
                };
                match (newer.sure, older.sure) {
                    (true, _) => 0.,
                    (false, true) => std::f64::consts::FRAC_1_SQRT_2,
                    (false, false) => 0.5,
                }
            }
            _ => 0.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gearbox {
    Manual,
    Automatic,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Condition {
    New,
    // A dealer's own car, sold after a few thousand kilometres.
    Demo,
    // Trade Me files certified used cars under Used as well.
    Used,
}
impl Condition {
    pub fn name(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Demo => "Ex-demo",
            Self::Used => "Used",
        }
    }

    /// Read from what a results page says. Nothing is known without one.
    pub fn read(bike: bool, facts: &V, year: i64, km: Option<i64>, now: f64) -> Option<Self> {
        match facts.as_object()?.get("condition").and_then(V::as_str) {
            Some("new") => Some(Self::New),
            Some("demo") => Some(Self::Demo),
            // Trade Me files every other car under Used. It says nothing for a
            // motorcycle, so one that could be new stays unknown.
            _ if bike && year as f64 >= now.floor() - 2. && km.is_none_or(|km| km < 200) => None,
            _ => Some(Self::Used),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fuel {
    Petrol,
    Diesel,
    // Trade Me files the same mild hybrid under either name, so this fits both.
    Hybrid,
    PlugIn,
    Electric,
}
impl Fuel {
    fn alike(self, other: Self) -> bool {
        self == other
            || matches!(
                (self, other),
                (Self::Hybrid, Self::Petrol | Self::Diesel)
                    | (Self::Petrol | Self::Diesel, Self::Hybrid)
            )
    }
}

/// An advert as stored. `facts` is what the results page said, `specs` what the
/// vehicle's own page said.
#[derive(Default)]
pub struct Advert<'a> {
    pub bike: bool,
    pub make: &'a str,
    pub model: &'a str,
    pub title: &'a str,
    pub year: i64,
    pub km: Option<i64>,
    pub fuel: Option<&'a str>,
    pub engine: Option<&'a str>,
    pub specs: V,
    pub facts: V,
    pub description: Option<&'a str>,
}

#[derive(Clone, Debug)]
pub struct Traits {
    pub bike: bool,
    pub year: i64,
    pub age: f64,
    pub km: Option<f64>,
    pub era: Option<Era>,
    pub gearbox: Option<Gearbox>,
    pub fuel: Option<Fuel>,
    pub cc: Option<f64>,
    pub body: Option<String>,
    pub all_wheels: bool,
    pub nz_new: Option<bool>,
    pub dealer: Option<bool>,
    pub condition: Option<Condition>,
    /// Everything else in the title, such as the trim.
    pub words: BTreeSet<String>,
    /// A kit car, a wreck or something for parts. It has no peers.
    pub odd: bool,
}

// Words that say nothing about which vehicle it is.
const NOISE: &str = " the and with for new nz km kms low very super only just in on no of to a an now \
great good nice tidy sale special price reduced owner owners wof rego reg service history excellent \
condition mint clean stunning immaculate car vehicle bike motorcycle asking sharp fresh import imported \
jap japan auto automatic manual petrol diesel hybrid ev electric electronic finance available from as \
is at it ";
const ODD: [&str; 16] = [
    "exocet",
    "replica",
    "kit car",
    "kitcar",
    "wrecking",
    "wrecked",
    "write off",
    "for parts",
    "parts only",
    "parts car",
    "damaged",
    "deregistered",
    "de-registered",
    "not running",
    "non runner",
    "unfinished project",
];

fn digits(text: &str) -> Option<f64> {
    let text: String = text.chars().filter(char::is_ascii_digit).collect();
    text.parse().ok()
}

impl Traits {
    pub fn read(ad: &Advert, now: f64) -> Self {
        let fact = |key: &str| ad.facts[key].as_str();
        let spec = |key: &str| ad.specs[key].as_str();
        let detail = fact("detail").or(spec("Model detail")).unwrap_or("");
        let text = format!("{} {detail}", ad.title).to_lowercase();
        // A long title ends in dots on a results page, in the middle of a word.
        let whole = text.split_whitespace().filter(|w| !w.ends_with("..."));
        let mut words: BTreeSet<String> = whole
            .flat_map(|w| w.split(|c: char| !(c.is_alphanumeric() || c == '.')))
            .map(|w| w.trim_matches('.').to_owned())
            .collect();
        let named = |phrase: &str| text.contains(phrase);
        let has = |list: &[&str]| list.iter().any(|w| words.contains(*w));

        let gearbox = match fact("gearbox").or(spec("Transmission")) {
            Some(kind) if kind.to_lowercase().contains("manual") => Some(Gearbox::Manual),
            Some(_) => Some(Gearbox::Automatic),
            None if has(&["manual", "5mt", "6mt"]) => Some(Gearbox::Manual),
            None if has(&["auto", "automatic", "tiptronic", "cvt", "dsg", "6at", "8at"]) => {
                Some(Gearbox::Automatic)
            }
            None => None,
        };
        let fuel = fact("fuel").or(spec("Fuel type")).or(ad.fuel);
        let fuel = fuel.map(str::to_lowercase).and_then(|f| {
            let is = |s: &str| f.contains(s);
            Some(match () {
                () if is("plug") => Fuel::PlugIn,
                () if is("hybrid") => Fuel::Hybrid,
                () if is("diesel") => Fuel::Diesel,
                () if is("petrol") => Fuel::Petrol,
                () if is("electric") => Fuel::Electric,
                () => return None,
            })
        });
        let cc = ad.facts["cc"].as_f64();
        let cc = cc.or_else(|| digits(spec("Engine size").or(ad.engine)?));
        let body = fact("body").or(spec("Body style"));
        let origin = fact("origin").or(spec("Import history"));
        let drive = [
            "4wd", "awd", "4x4", "4motion", "quattro", "xdrive", "4matic",
        ];
        let all_wheels = has(&drive) || ad.facts["awd"] == true;
        let odd = ODD.iter().any(|phrase| named(phrase))
            || ad.description.is_some_and(|d| {
                let d = d.to_lowercase().replace("re-", "re").replace("de-", "de");
                // A re-certified car is back on the road.
                d.contains("deregistered")
                    && !["recertified", "reregistered", "recomplied"]
                        .iter()
                        .any(|w| d.contains(w))
            });

        let mut own: BTreeSet<String> = [ad.make, ad.model]
            .iter()
            .flat_map(|name| name.split([' ', '-']))
            .map(str::to_lowercase)
            .collect();
        for name in [ad.make, ad.model] {
            own.insert(vehicle::compact(name).to_lowercase());
        }
        words.retain(|w| {
            !w.is_empty()
                && !own.contains(w)
                && !NOISE.contains(&format!(" {w} "))
                && !(w.len() == 4
                    && (w.starts_with("19") || w.starts_with("20"))
                    && digits(w) > Some(1900.))
        });
        let model = vehicle::canonical(ad.bike, ad.make, ad.model).to_lowercase();
        let make = vehicle::compact(ad.make);
        let family = Family::of(ad.bike, &make, &model);
        let era = family.and_then(|f| f.generation(ad.year, &words));
        // Several models can share a family. The model then acts like a trim.
        words.insert(format!("={model}"));

        let age = (now - ad.year as f64).max(0.);
        Self {
            bike: ad.bike,
            year: ad.year,
            age,
            km: ad.km.and_then(|km| match km {
                // "260 km" on an old car means 260,000.
                ..20 if age >= 3. => None,
                20..1000 if age >= 3. => Some(km as f64 * 1000.),
                0.. => Some(km as f64),
                _ => None,
            }),
            era,
            gearbox,
            fuel,
            cc: cc.filter(|cc| (40. ..12000.).contains(cc)),
            body: body.filter(|b| *b != "Other").map(str::to_owned),
            all_wheels,
            nz_new: origin.map(|o| o.to_lowercase().contains("nz")),
            dealer: ad.facts["dealer"].as_bool(),
            condition: Condition::read(ad.bike, &ad.facts, ad.year, ad.km, now),
            words,
            odd,
        }
    }

    /// Whether a buyer of one would look at the other.
    pub fn rivals(&self, other: &Self) -> bool {
        let years = 3. + self.age.min(other.age) / 5.;
        !self.odd
            && !other.odd
            && match (self.era, other.era) {
                (Some(a), Some(b)) => a.shared(b) > 0.,
                (None, None) => true,
                _ => false,
            }
            && self.year.abs_diff(other.year) as f64 <= years
            && self.fuel.zip(other.fuel).is_none_or(|(a, b)| a.alike(b))
    }
}

/// The name of a vehicle's generation, such as `NB`.
pub fn generation(ad: &Advert, era: Option<Era>) -> Option<&'static str> {
    let make = vehicle::compact(ad.make);
    let model = vehicle::canonical(ad.bike, ad.make, ad.model);
    let family = Family::of(ad.bike, &make, &model)?;
    era.filter(|e| e.sure)
        .map(|e| family.generations[e.index].name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(model: &str, title: &str, year: i64, facts: V) -> Traits {
        let ad = Advert {
            make: "mazda",
            model,
            title,
            year,
            km: Some(100_000),
            facts,
            ..Default::default()
        };
        Traits::read(&ad, 2026.9)
    }

    #[test]
    fn every_family_is_in_order_and_listed_once() {
        for f in families() {
            assert!(f.make.chars().all(|c| c.is_ascii_alphanumeric()));
            assert!(!f.models.is_empty() && !f.generations.is_empty());
            let years: Vec<_> = f.generations.iter().filter_map(|g| g.year).collect();
            assert!(
                years.is_sorted_by(|a, b| a < b),
                "{} {:?}",
                f.make,
                f.models
            );
            for m in &f.models {
                let model = m.replace('#', "20").replace('*', "s");
                let found = Family::of(false, f.make, &model).unwrap();
                assert!(std::ptr::eq(found, f), "{} {model} is on two lines", f.make);
            }
        }
        assert!(Family::of(true, "mazda", "mx5").is_none());
    }

    #[test]
    fn years_and_words_choose_the_generation() {
        let era = |title, year| read("mx-5", title, year, V::Null).era.unwrap();
        let sure = |index| Era { index, sure: true };
        assert_eq!(era("1994 Mazda MX-5", 1994), sure(0));
        assert_eq!(era("2002 Mazda MX-5", 2002), sure(1));
        // Both were sold in 2005, unless the seller says which one it is.
        assert!(!era("2005 Mazda MX-5", 2005).sure);
        assert_eq!(era("2005 Mazda MX-5 NB", 2005), sure(1));
        assert_eq!(era("2005 Mazda MX-5 NC1", 2005), sure(2));
        assert_eq!(era("2006 Mazda MX-5 NB8", 2006), sure(1));
        assert_eq!(era("2015 Mazda MX-5 ND", 2015), sure(3));
        // A mention cannot move a car to a generation from other years.
        assert_eq!(era("2018 Mazda MX-5 with NA badges", 2018), sure(3));
        assert!(read("mx-5", "1970 Mazda MX-5", 1970, V::Null).era.is_none());
    }

    #[test]
    fn shared_generations_stay_a_product_of_unit_vectors() {
        let part = |e: Era| {
            let mut v = [0f64; 4];
            v[e.index] = 1.;
            if !e.sure {
                v[e.index] = 0.5f64.sqrt();
                v[e.index - 1] = 0.5f64.sqrt();
            }
            v
        };
        let all: Vec<_> = (0..4)
            .flat_map(|index| [true, false].map(|sure| Era { index, sure }))
            .filter(|e| e.index > 0 || e.sure)
            .collect();
        for &a in &all {
            for &b in &all {
                let dot: f64 = part(a).iter().zip(part(b)).map(|(x, y)| x * y).sum();
                assert!((a.shared(b) - dot).abs() < 1e-9, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn rivals_share_a_generation_an_age_and_a_fuel() {
        let mx = |year| read("mx-5", "Mazda MX-5", year, V::Null);
        assert!(mx(1999).rivals(&mx(2003)));
        assert!(!mx(1994).rivals(&mx(1999)));
        assert!(!mx(2016).rivals(&mx(2025)));
        let fuel = |fuel| read("mx-5", "Mazda MX-5", 2018, json!({ "fuel": fuel }));
        assert!(!fuel("Petrol").rivals(&fuel("Diesel")));
        assert!(fuel("Hybrid").rivals(&fuel("Diesel")));
        assert!(!fuel("Plug-in hybrid").rivals(&fuel("Petrol")));
        assert!(!read("mx-5", "2016 Mazda MX-5 Exocet", 2016, V::Null).rivals(&mx(2016)));
    }

    #[test]
    fn adverts_are_read_from_any_source_and_mistakes_are_put_right() {
        let mut ad = Advert {
            make: "mazda",
            model: "mx-5",
            title: "1991 Mazda MX-5 VS Edition 5 speed manual low km...",
            year: 1991,
            km: Some(260),
            engine: Some("1,597 cc"),
            fuel: Some("Petrol"),
            ..Default::default()
        };
        let t = Traits::read(&ad, 2026.9);
        assert_eq!(t.km, Some(260_000.));
        assert_eq!(
            (t.gearbox, t.fuel),
            (Some(Gearbox::Manual), Some(Fuel::Petrol))
        );
        assert_eq!(t.cc, Some(1597.));
        let words: Vec<_> = t.words.iter().map(String::as_str).collect();
        // The 5 of "Edition 5" goes with the model name, which is no loss.
        assert_eq!(words, ["=mx5", "edition", "speed", "vs"]);
        ad.km = Some(10);
        assert_eq!(Traits::read(&ad, 2026.9).km, None);
        ad.year = 2026;
        assert_eq!(Traits::read(&ad, 2026.9).km, Some(10.));
        // The results page wins over an older visit to the vehicle's page.
        ad.specs = json!({"Transmission":"Manual","Import history":"NZ New","Body style":"Other"});
        ad.facts =
            json!({"gearbox":"Tiptronic","origin":"Imported","dealer":true,"awd":true,"cc":1998});
        let t = Traits::read(&ad, 2026.9);
        assert_eq!(
            (t.gearbox, t.nz_new),
            (Some(Gearbox::Automatic), Some(false))
        );
        assert_eq!(
            (t.dealer, t.all_wheels, t.cc),
            (Some(true), true, Some(1998.))
        );
        assert_eq!(t.body, None);
        ad.description = Some("<p>Currently de-registered</p>");
        assert!(Traits::read(&ad, 2026.9).odd);
    }
}
