# Comparison engine

Motorwatch tells you whether a price is good. This document says how it decides, why it decides that way, and how to check it.

## What was wrong

Two pieces of code worked out a median, each in its own way.

- The vehicle list took every vehicle of the same model up to two years older or newer.
- Deals did the same, with a year and an odometer window that each watch had to set by hand.

Neither looked at anything else. An audit of the live database and of 22 markets on Trade Me found these faults:

| Fault | Example |
| --- | --- |
| Generations mixed | A 2005 MX-5 is an NB. It was compared with 2006 and 2007 NCs. |
| Gearbox, trim and engine ignored | A Golf GTI was compared with a 1.2 TSI. A diesel Ghibli was compared with a petrol one. |
| Mileage ignored | 48,000 km and 216,000 km counted the same in the vehicle list. |
| Typing mistakes trusted | A 1991 car with "260" km means 260,000. |
| Kit cars counted | An Exocet is listed as an MX-5. |
| A capped search lowered the median | A Maserati watch limited to $30,000 never saw the dearer ones, so everything looked expensive. |
| No sign of doubt | A median of two cars looked as sure as a median of forty. |

## How it works now

There is one engine, in `src/valuation.rs`. The list, the deals, the messages and the assistant tools all read its answer.

1. **Read the traits.** `valuation/traits.rs` turns a listing into generation, gearbox, fuel, engine, body, drive, origin, seller, condition, distance and trim words.
2. **Gather the market.** All vehicles of a model family are read together. A family is a line in `src/valuation/generations.txt`, such as `mazda axela mazda3 3` or `bmw 3#`. A model that is not listed is its own family.
3. **Estimate.** `valuation/model.rs` estimates what a vehicle like this one is usually advertised for. It uses every *other* vehicle and never the vehicle's own price.
4. **State the doubt.** Each estimate has a range that holds about 8 in 10 similar vehicles.
5. **Judge.** The price is rated against that range, not against a fixed percentage.

### The estimate

The model is a Gaussian process on the logarithm of the price. In plain terms, two vehicles inform each other as far as they share things buyers pay for. The market itself shows what each thing is worth.

- Sharing a generation, gearbox, drive, seller type and so on each adds some similarity.
- Every trim word, such as `gti`, `sr5` or `takami`, has its own effect. Nobody has to list trims. A word that does not move prices ends up with an effect near zero.
- Distance and age lower the price along a slope that each market can adjust.
- An advert that leaves out the engine size is taken to have the usual one for its generation and fuel.
- An advert that fits nothing, such as a typing mistake, loses influence instead of dragging the others with it.

This suits the data for three reasons. It works with ten vehicles, because it starts from sensible assumptions and moves only as far as the evidence allows. It knows how unsure it is. Leaving each vehicle out has an exact formula, so one matrix inversion prices a whole market fairly.

### Generations are written down, not learned

Prices cannot reveal that an NA and an NB MX-5 appeal to different buyers, because they cost about the same. `src/valuation/generations.txt` holds that knowledge as one line per family. In the year that a generation changed, the seller's own words (`NB`, `Mk7`, `N80`) decide. Without them the vehicle counts half towards each.

Vehicles of another generation are never shown or counted as comparisons. They still help the engine learn, for example, what 50,000 km costs.

### Ratings

| Rating | Meaning |
| --- | --- |
| Great | Below the range. About 1 in 10 similar vehicles. |
| Good | In the cheapest quarter. |
| Fair | The middle half. |
| Above | In the dearest quarter. |
| High | Above the range. |
| Check | So far below that a mistake, damage or a scam is more likely than a bargain. |

A watch for deals reports Great, Good and Check. Its minimum discount applies on top.

There is no estimate when fewer than two vehicles are comparable, when the range would be too wide to help, or when the vehicle is a kit car, a wreck or for parts.

## Data from Trade Me

A results page carries a full structured record of all 22 vehicles on it, which Motorwatch used to ignore. It now keeps gearbox, trim, body, drive, origin, owners, condition, seller type and on-road costs. This costs no extra requests.

A search with limits sees only part of its market. Once a day Motorwatch also reads the results pages of the same model without those limits. These vehicles are evidence only. They are kept in `market_evidence` and never appear in the list, in alerts or in assistant results.

Vehicles that left Trade Me in the last 120 days still count as evidence.

### New, ex-demo or used

In 2,740 real records, Trade Me gave brand new cars code 1, ex-demo cars code 2 and certified used cars code 4. Used cars had no code. Classic cars had none either, so they cannot be told from other used cars. Motorcycles only have an `isNew` flag that many sellers of new ones leave out. A motorcycle up to two years old without the flag or any real distance therefore stays unknown.

Condition has a small weight. Settings from 0.05 to 0.3 all gave the same typical miss, 7.4% to 7.6%, because age and distance already tell most of the difference. Without any weight, the 38 ex-demo cars in unseen markets were estimated 4% too high. With it they are 2% too high. The vehicles named as similar share the condition when at least three do.

## Cost

An estimate changes only when its own family changes. Triggers note the family, and a check, or a worker that looks once a minute, works it out once and stores the answer in `valuations`. Reading a page costs one indexed join.

Valuing 20,000 vehicles took 0.6 seconds in a release build, or 1.4 seconds when they were all one family. The work grows with the cube of the group size, so a large family is split into overlapping blocks of neighbouring years. The total then grows in line with the number of vehicles.

## How good is it

Each price was predicted from the other vehicles only. The settings were tuned on 15 markets and then tried on markets that the tuning never saw. "Typical miss" is the median difference between the prediction and the asking price.

| | Vehicles | Old median | Engine |
| --- | --- | --- | --- |
| Typical miss, tuned markets | 1,282 | 15.2% | 7.5% |
| Typical miss, unseen markets | 1,002 | 15.4% | 7.5% |
| Wrong by over 30%, unseen markets | 1,002 | 25.4% | 7.4% |

On the unseen markets the 80% range held 79% of the prices.

The gain is not even. On the MX-5 the typical miss is 8.6%, and the old median missed by 8.1%. A two-year window happens to suit that model. The Commodore gains most, from 39.7% to 12.1%.

To repeat this on a copy of a database, set `MOTORWATCH_BACKTEST` to its path and run `cargo test --release backtest -- --ignored --nocapture`.

Near-identical dealer stock could make this look better than it is, so all but one of each such group was removed first.

These ideas were tried and left out:

- **Days since listing.** It moved prices by 2% at most.
- **A stronger pull between near twins.** It helped the MX-5 and made every other market worse.

## Limits

- These are asking prices. Trade Me does not publish what a vehicle sold for.
- Wear and damage are only known from the words that a seller uses.
- Some dealers list a car with 10 km as Used. Motorwatch repeats what Trade Me says, and the distance corrects the estimate.
- The generation table was written by hand and covers common models in New Zealand. Other models are compared by age.

## Alternatives

| Approach | Why not |
| --- | --- |
| Stricter windows on the median | Splitting by generation and gearbox alone was *worse* than before (23% typical miss), because the groups became tiny. |
| Gradient boosted trees | They need thousands of examples per market. A watch has dozens. |
| Ask a language model | It is slow, costs money, cannot be repeated exactly and does not know this week's market. |
