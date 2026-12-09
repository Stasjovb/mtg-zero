//! The hidden deck's posterior given the cards the viewer SAW (ENGINE.md 140; the Fable review's H1).
//!
//! The deal's model: a deck D from the prior, shuffled uniformly; the viewer has seen the identities of some of
//! its physical cards (R: `sample::knowledge`'s `required`, each one a distinct card of the deck), and which cards
//! it saw did not depend on what they are - the same model as the uniform deal of the rest. Under it
//! P(saw R | D) is proportional to prod_i C(D_i, R_i): a seen Lightning Bolt is likelier from a 60 with four Bolts
//! than from one with two. The posterior is P(D) prod_i C(D_i, R_i), not P(D) [D holds R].
//!
//! Each test compares a prior's request with the truth: decks of the prior with nothing shown, shuffled, their
//! first k cards looked at, kept when those are exactly R (or, on a 75 small enough to list every 60, the exact
//! posterior by enumeration). The constructed tests fail on 267ae603 (the request was P(D) [D holds R]: two
//! Bolts seen, 3.67 Bolts against a true 3.85); the table prior's pass there too (its fill is independent draws,
//! so R plus a fresh fill is already the posterior of what was seen).

use engine::az::constructed::Decklist;
use engine::az::hidden_decks::{check_sample, seen_weight, sighting_weight, ConstructedPrior, DealCache, DeckPrior, DeckWant, PickWant, SampledDeck, Seen, Sight, TablePrior};
use engine::db::CardDb;
use engine::rng::Rng;

fn cdb() -> &'static CardDb {
    CardDb::constructed()
}

/// The Delver 75 (main, sideboard) and its prior.
fn delver_prior() -> (Vec<u16>, Vec<u16>, ConstructedPrior) {
    let dl = Decklist::izzet_delver();
    let main = Decklist::ids(cdb(), &dl.main).unwrap();
    let side = Decklist::ids(cdb(), &dl.sideboard).unwrap();
    assert_eq!((main.len(), side.len()), (60, 15));
    let prior = ConstructedPrior::new(&main, &side);
    (main, side, prior)
}

fn count(deck: &[u16], d: u16) -> usize {
    deck.iter().filter(|&&x| x == d).count()
}

/// The truth by simulation: `draw(n)` gives n decks of the prior with nothing shown; each is shuffled (its first
/// `shown.len()` places, a partial Fisher-Yates) and kept when those cards are exactly `shown`. Returns the kept
/// decks' histogram of `card`'s copies (0..=8) and the number kept.
fn truth_by_looking(draw: &mut dyn FnMut(usize, &mut Rng) -> Vec<SampledDeck>, shown: &[u16], card: u16, sims: usize, rng: &mut Rng) -> ([f64; 9], usize) {
    let k = shown.len();
    let mut hist = [0.0f64; 9];
    let mut kept = 0usize;
    let mut done = 0;
    while done < sims {
        let chunk = (sims - done).min(20_000);
        for s in draw(chunk, rng) {
            let mut d = s.deck;
            for i in 0..k {
                let j = i + rng.below((d.len() - i) as u32) as usize;
                d.swap(i, j);
            }
            let mut seen = d[..k].to_vec();
            seen.sort_unstable();
            if seen == shown {
                kept += 1;
                hist[count(&d, card)] += 1.0;
            }
        }
        done += chunk;
    }
    (hist, kept)
}

/// Mean and its standard error of a histogram of counts with `n` observations.
fn mean_se(hist: &[f64; 9], n: usize) -> (f64, f64) {
    let n = n as f64;
    let m: f64 = hist.iter().enumerate().map(|(c, &h)| c as f64 * h).sum::<f64>() / n;
    let m2: f64 = hist.iter().enumerate().map(|(c, &h)| (c * c) as f64 * h).sum::<f64>() / n;
    (m, ((m2 - m * m) / n).sqrt())
}

/// The request's copies of `card` (0..=8) in `n` samples.
fn request_hist(prior: &dyn DeckPrior, want: &DeckWant, card: u16, n: usize, rng: &mut Rng) -> [f64; 9] {
    let mut hist = [0.0f64; 9];
    for _ in 0..n {
        let s = prior.sample(want, rng);
        check_sample(prior, want, &s).unwrap();
        hist[count(&s.deck, card)] += 1.0;
    }
    hist
}

/// The two histograms agree: the means within 4.5 combined standard errors, and every count's share too (a
/// two-proportion test, the shares pooled: both samples come from one law when the request is the posterior).
fn assert_same_law(label: &str, truth: &[f64; 9], kept: usize, req: &[f64; 9], n: usize) {
    let (mt, st) = mean_se(truth, kept);
    let (mr, sr) = mean_se(req, n);
    let z = (mt - mr) / (st * st + sr * sr).sqrt();
    println!("{label}: TRUE posterior {mt:.4} +- {st:.4} ({kept} kept); the request {mr:.4} +- {sr:.4}; {z:.1} se");
    assert!(z.abs() < 4.5, "{label}: the request is not the posterior of the seen cards: truth {mt:.4} +- {st:.4}, request {mr:.4} +- {sr:.4} ({z:.1} se)");
    for c in 0..9 {
        let (p, q) = (truth[c] / kept as f64, req[c] / n as f64);
        let pooled = (truth[c] + req[c]) / (kept + n) as f64;
        if pooled == 0.0 {
            continue;
        }
        let se = (pooled * (1.0 - pooled) * (1.0 / kept as f64 + 1.0 / n as f64)).sqrt();
        assert!((p - q).abs() < 4.5 * se, "{label}: {c} copies: truth {p:.4}, request {q:.4} ({:.1} se)", (p - q) / se);
    }
}

/// The Delver 75 (the review's probe, made a test): the request of a 60 given seen cards against the truth by
/// looking at the first cards of the plain prior's shuffled decks. On 267ae603: one Pyroblast seen (0 main, 3
/// side) 2.27 copies against a true 2.56, two Lightning Bolts (4 main) 3.67 against 3.85 (27-38 se).
#[test]
fn the_hidden_60_is_the_posterior_of_the_cards_the_viewer_saw() {
    let db = cdb();
    let (_, _, prior) = delver_prior();
    let id = |s: &str| db.expect_id(s).unwrap();
    let plain = DeckWant { db, n: 60, shown: &[], companion: None, tilt: None, pick: None, seen: None };
    let mut draw = |n: usize, rng: &mut Rng| prior.sample_k(&plain, &[], n, rng);
    for (label, shown, card, sims) in [
        ("one Pyroblast seen (0 main, 3 side)", vec![id("Pyroblast")], id("Pyroblast"), 300_000usize),
        ("two Lightning Bolts seen (4 main)", vec![id("Lightning Bolt"), id("Lightning Bolt")], id("Lightning Bolt"), 1_000_000),
        ("a Pyroblast and an Unholy Heat seen (Heat: 2 main, 1 side)", vec![id("Pyroblast"), id("Unholy Heat")], id("Unholy Heat"), 3_000_000),
    ] {
        let mut shown = shown;
        shown.sort_unstable();
        let mut rng = Rng::new(0x140 ^ shown.len() as u64 ^ (card as u64) << 16);
        let (truth, kept) = truth_by_looking(&mut draw, &shown, card, sims, &mut rng);
        let want = DeckWant { db, n: 60, shown: &shown, companion: None, tilt: None, pick: None, seen: None };
        let n = 40_000;
        let req = request_hist(&prior, &want, card, n, &mut rng);
        assert_same_law(label, &truth, kept, &req, n);
        // the deck reader's baseline is the same posterior's mean (exact, by the tables)
        let fill = prior.expected_fill(&want)[card as usize] + count(&shown, card) as f64;
        let (mr, sr) = mean_se(&req, n);
        assert!((fill - mr).abs() < 4.5 * sr, "{label}: expected_fill {fill:.4} against the request's {mr:.4} +- {sr:.4}");
    }
}

/// A 75 small enough to list every legal deck (a main of 12, a sideboard of 4): the request's law against the exact
/// posterior P_base(D) prod C(D_i, R_i), times the tilt per copy beyond R and a face-down pick's chance a + b y,
/// deck by deck (chi-square), by `sample` and by the one-table `sample_k`; `expected_fill` against the exact
/// marginals; and the exact posterior against the truth by looking (the formula is the simulated one).
#[test]
fn a_small_75_deals_the_exact_posterior_of_the_seen_cards() {
    let db = cdb();
    let id = |s: &str| db.expect_id(s).unwrap();
    let (a, b, c, d, e, f) = (id("Brainstorm"), id("Ponder"), id("Lightning Bolt"), id("Daze"), id("Pyroblast"), id("Karakas"));
    let main: Vec<u16> = [(a, 4), (b, 4), (c, 2), (d, 2)].iter().flat_map(|&(x, n)| std::iter::repeat_n(x, n)).collect();
    let side: Vec<u16> = [(c, 1), (e, 2), (f, 1)].iter().flat_map(|&(x, n)| std::iter::repeat_n(x, n)).collect();
    let prior = ConstructedPrior::new(&main, &side);
    // the 75's entries (sorted by definition) and their copies in the main and in all
    let mut list: Vec<(u16, u8, u8)> = vec![(a, 4, 4), (b, 4, 4), (c, 2, 3), (d, 2, 2), (e, 0, 2), (f, 0, 1)];
    list.sort_unstable();
    // every legal 12 (count vectors), with its swaps
    let mut decks: Vec<Vec<u8>> = Vec::new();
    let mut cur = vec![0u8; list.len()];
    fn rec(k: usize, left: i32, list: &[(u16, u8, u8)], cur: &mut Vec<u8>, out: &mut Vec<Vec<u8>>) {
        if k == list.len() {
            if left == 0 {
                out.push(cur.clone());
            }
            return;
        }
        for x in 0..=list[k].2 {
            if (x as i32) <= left {
                cur[k] = x;
                rec(k + 1, left - x as i32, list, cur, out);
            }
        }
    }
    rec(0, 12, &list, &mut cur, &mut decks);
    let swaps = |v: &[u8]| -> usize { v.iter().zip(&list).map(|(&x, l)| x.saturating_sub(l.1) as usize).sum() };
    let mut by = [0.0f64; 5];
    for v in &decks {
        by[swaps(v)] += 1.0;
    }
    assert_eq!(&by[..], prior.decks_by_swaps(), "the base prior's count of decks by swaps");
    let deck_of = |v: &[u8]| -> Vec<u16> { list.iter().zip(v).flat_map(|(l, &x)| std::iter::repeat_n(l.0, x as usize)).collect() };
    let index_of = |deck: &[u16]| -> usize {
        let v: Vec<u8> = list.iter().map(|l| count(deck, l.0) as u8).collect();
        decks.iter().position(|x| *x == v).expect("a listed deck")
    };
    let binom = |n: u8, k: u8| -> f64 { (0..k).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64) };
    let mut shown = vec![b, b, c, e];
    shown.sort_unstable();
    let r: Vec<u8> = list.iter().map(|l| count(&shown, l.0) as u8).collect();
    let tilt_of = |x: u16| -> f64 { if x == a { 3.0 } else if x == d { 0.4 } else if x == f { 2.0 } else { 1.0 } };
    let legal = {
        let mut v = vec![c, e];
        v.sort_unstable();
        v
    };
    let pw = PickWant { legal: legal.clone(), a: 1.0, b: 2.0 };
    // the exact posterior of a request: base x prod C(D_i, R_i) x tilt^(D_i - R_i) x (a + b y)
    let exact = |tilted: bool, pick: bool| -> Vec<f64> {
        let mut p: Vec<f64> = decks
            .iter()
            .map(|v| {
                let mut w = 1.0 / (5.0 * by[swaps(v)]);
                let mut y = 0usize;
                for (k, l) in list.iter().enumerate() {
                    if v[k] < r[k] {
                        return 0.0;
                    }
                    w *= binom(v[k], r[k]);
                    if tilted {
                        w *= tilt_of(l.0).powi((v[k] - r[k]) as i32);
                    }
                    if legal.contains(&l.0) {
                        y += (v[k] - r[k]) as usize;
                    }
                }
                if pick {
                    w *= pw.a + pw.b * y as f64;
                }
                w
            })
            .collect();
        let z: f64 = p.iter().sum();
        p.iter_mut().for_each(|x| *x /= z);
        p
    };
    let chi2 = |label: &str, p: &[f64], hist: &[f64], n: usize| {
        let (mut x2, mut df, mut worst) = (0.0f64, 0usize, 0.0f64);
        for (i, (&pi, &h)) in p.iter().zip(hist).enumerate() {
            if pi == 0.0 {
                assert_eq!(h, 0.0, "{label}: deck {i} has probability 0 and was dealt");
                continue;
            }
            let ex = pi * n as f64;
            x2 += (h - ex) * (h - ex) / ex;
            df += 1;
            worst = f64::max(worst, ((h - ex) / ex.sqrt()).abs());
        }
        let df = (df - 1) as f64;
        println!("{label}: chi-square {x2:.1} on {df} df, worst deck {worst:.1} se");
        assert!(x2 < df + 6.0 * (2.0 * df).sqrt() && worst < 5.5, "{label}: chi-square {x2:.1} on {df} df, worst deck {worst:.1} se: not the exact posterior");
    };
    let n = 200_000;
    for (tilted, pick) in [(false, false), (true, false), (false, true), (true, true)] {
        let label = format!("request (tilt {tilted}, pick {pick})");
        let want = DeckWant { db, n: 12, shown: &shown, companion: None, tilt: if tilted { Some(&tilt_of) } else { None }, pick: if pick { Some(&pw) } else { None }, seen: None };
        let p = exact(tilted, pick);
        let mut rng = Rng::new(0x5A11 ^ (tilted as u64) << 1 ^ pick as u64);
        let mut h1 = vec![0.0f64; decks.len()];
        for _ in 0..n {
            let s = prior.sample(&want, &mut rng);
            check_sample(&prior, &want, &s).unwrap();
            h1[index_of(&s.deck)] += 1.0;
        }
        chi2(&format!("{label} by sample"), &p, &h1, n);
        let mut hk = vec![0.0f64; decks.len()];
        for s in prior.sample_k(&want, &[], n, &mut rng) {
            hk[index_of(&s.deck)] += 1.0;
        }
        chi2(&format!("{label} by sample_k"), &p, &hk, n);
        // `sample_k` is K `sample`s, draw for draw (ENGINE.md 140: one table per request)
        let (mut r1, mut r2) = (Rng::new(77), Rng::new(77));
        let one: Vec<SampledDeck> = (0..40).map(|_| prior.sample(&want, &mut r1)).collect();
        assert_eq!(prior.sample_k(&want, &[], 40, &mut r2), one, "{label}: sample_k is not the K samples");
        // the expected fill: the untilted posterior's marginals beyond R, exactly
        if !tilted {
            let fill = prior.expected_fill(&want);
            for (k, l) in list.iter().enumerate() {
                let m: f64 = decks.iter().zip(&p).map(|(v, &pi)| pi * (v[k] - r[k].min(v[k])) as f64).sum();
                assert!((fill[l.0 as usize] - m).abs() < 1e-9, "{label}: {}'s fill {} against the exact {m}", db.def(l.0).name, fill[l.0 as usize]);
            }
        }
    }
    // The exact posterior is the truth by looking: plain decks, shuffled, the first four kept when they are R.
    let plain = DeckWant { db, n: 12, shown: &[], companion: None, tilt: None, pick: None, seen: None };
    let mut rng = Rng::new(0x100C);
    let mut hist = vec![0.0f64; decks.len()];
    let mut kept = 0usize;
    for _ in 0..40 {
        for s in prior.sample_k(&plain, &[], 50_000, &mut rng) {
            let mut v = s.deck;
            for i in 0..4 {
                let j = i + rng.below((v.len() - i) as u32) as usize;
                v.swap(i, j);
            }
            let mut seen = v[..4].to_vec();
            seen.sort_unstable();
            if seen == shown {
                kept += 1;
                hist[index_of(&v)] += 1.0;
            }
        }
    }
    chi2("the truth by looking against the exact posterior", &exact(false, false), &hist, kept);
    // `seen_weight` (the likelihood a caller can read, ENGINE.md 140): prod C(D_i, R_i)
    for v in &decks {
        let deck = deck_of(v);
        let w: f64 = (0..list.len()).map(|k| if v[k] < r[k] { 0.0 } else { binom(v[k], r[k]) }).product();
        assert!((seen_weight(&deck, &shown) - w).abs() < 1e-12);
    }
    // ENGINE.md 140.9: how the cards were seen. The two Ponders: a search's find first, then one seen blind; the
    // Bolt: a search's find; the Pyroblast: no sighting (a copy held unseen, as a payment's pinned card). The exact
    // posterior: base x per card the product over its blind sightings j of (D - j) x [D >= R] (x tilt x pick).
    let mut seen = vec![Seen::of_order(b, &[true, false]), Seen::of_order(c, &[true])];
    seen.sort_by_key(|x| x.def);
    let exact_seen = |tilted: bool, pick: bool| -> Vec<f64> {
        let mut p: Vec<f64> = decks
            .iter()
            .map(|v| {
                let mut w = 1.0 / (5.0 * by[swaps(v)]);
                let mut y = 0usize;
                for (k, l) in list.iter().enumerate() {
                    if v[k] < r[k] {
                        return 0.0;
                    }
                    if l.0 == b {
                        w *= v[k] as f64 - 1.0; // the blind one, after the find
                    } else if l.0 == a || l.0 == d || l.0 == f {
                        w *= binom(v[k], r[k]); // (none shown: 1)
                    }
                    if tilted {
                        w *= tilt_of(l.0).powi((v[k] - r[k]) as i32);
                    }
                    if legal.contains(&l.0) {
                        y += (v[k] - r[k]) as usize;
                    }
                }
                if pick {
                    w *= pw.a + pw.b * y as f64;
                }
                w
            })
            .collect();
        let z: f64 = p.iter().sum();
        p.iter_mut().for_each(|x| *x /= z);
        p
    };
    for (tilted, pick) in [(false, false), (true, false), (false, true), (true, true)] {
        let label = format!("request with sightings (tilt {tilted}, pick {pick})");
        let want = DeckWant { db, n: 12, shown: &shown, companion: None, tilt: if tilted { Some(&tilt_of) } else { None }, pick: if pick { Some(&pw) } else { None }, seen: Some(&seen) };
        let p = exact_seen(tilted, pick);
        let mut rng = Rng::new(0x5EE ^ (tilted as u64) << 1 ^ pick as u64);
        let mut h1 = vec![0.0f64; decks.len()];
        for _ in 0..n {
            let s = prior.sample(&want, &mut rng);
            check_sample(&prior, &want, &s).unwrap();
            h1[index_of(&s.deck)] += 1.0;
        }
        chi2(&format!("{label} by sample"), &p, &h1, n);
        let mut hk = vec![0.0f64; decks.len()];
        for s in prior.sample_k(&want, &[], n, &mut rng) {
            hk[index_of(&s.deck)] += 1.0;
        }
        chi2(&format!("{label} by sample_k"), &p, &hk, n);
        if !tilted {
            let fill = prior.expected_fill(&want);
            for (k, l) in list.iter().enumerate() {
                let m: f64 = decks.iter().zip(&p).map(|(v, &pi)| pi * (v[k] - r[k].min(v[k])) as f64).sum();
                assert!((fill[l.0 as usize] - m).abs() < 1e-9, "{label}: {}'s fill {} against the exact {m}", db.def(l.0).name, fill[l.0 as usize]);
            }
        }
    }
    for v in &decks {
        let deck = deck_of(v);
        let kb = list.iter().position(|l| l.0 == b).unwrap();
        let w: f64 = if (0..list.len()).any(|k| v[k] < r[k]) { 0.0 } else { v[kb] as f64 - 1.0 };
        assert!((sighting_weight(&deck, &shown, Some(&seen)) - w).abs() < 1e-12);
        assert_eq!(sighting_weight(&deck, &shown, None), seen_weight(&deck, &shown));
    }
}

/// The truth of a history of sightings by simulation (ENGINE.md 140.9): decks of the prior with nothing shown
/// (`draw`), each shuffled; the events in order - a blind sighting turns over the next card of the shuffled deck, a
/// search finds a card of its definition among the cards not yet turned over or found (the owner finds what it looks
/// for whenever the deck holds one; the rest then reshuffled, as a fetch does) - and the deck kept when every event
/// is as given. Returns the kept decks' histogram of `card`'s copies and the number kept.
fn truth_of_history(draw: &mut dyn FnMut(usize, &mut Rng) -> Vec<SampledDeck>, events: &[(u16, bool)], card: u16, sims: usize, rng: &mut Rng) -> ([f64; 9], usize) {
    let mut hist = [0.0f64; 9];
    let mut kept = 0usize;
    let mut done = 0;
    while done < sims {
        let chunk = (sims - done).min(20_000);
        'deck: for s in draw(chunk, rng) {
            let mut pool = s.deck.clone();
            rng.shuffle(&mut pool);
            for &(d, searched) in events {
                if searched {
                    match pool.iter().position(|&x| x == d) {
                        Some(i) => {
                            pool.swap_remove(i);
                            rng.shuffle(&mut pool);
                        }
                        None => continue 'deck,
                    }
                } else if pool.pop() != Some(d) {
                    continue 'deck;
                }
            }
            kept += 1;
            hist[count(&s.deck, card)] += 1.0;
        }
        done += chunk;
    }
    (hist, kept)
}

/// ENGINE.md 140.9 (the user's model of a search): the owner finds a card it looks for whenever the deck holds one, so
/// a search's find weighs a deck by [D_i > copies seen before], not by the D_i - j of a card seen blind. The Delver 75,
/// Volcanic Island: a fetch land's find alone, a find after one Volcanic seen blind, and one seen blind after a find -
/// the request with its sightings against the truth by simulation, and the identity-blind request (every copy seen
/// blind, ENGINE.md 140's model before this) off by many standard errors in each.
#[test]
fn a_search_finds_what_it_looks_for_whenever_the_deck_holds_one() {
    let db = cdb();
    let (_, _, prior) = delver_prior();
    let volc = db.expect_id("Volcanic Island").unwrap();
    let plain = DeckWant { db, n: 60, shown: &[], companion: None, tilt: None, pick: None, seen: None };
    let mut draw = |n: usize, rng: &mut Rng| prior.sample_k(&plain, &[], n, rng);
    for (label, events, sims) in [
        ("a fetch land finds a Volcanic Island", vec![(volc, true)], 60_000usize),
        ("one seen blind, then a fetch land finds another", vec![(volc, false), (volc, true)], 700_000),
        ("a fetch land finds one, then one is seen blind", vec![(volc, true), (volc, false)], 700_000),
    ] {
        let mut rng = Rng::new(0x5EA4C ^ events.len() as u64 ^ (events[0].1 as u64) << 8);
        let (truth, kept) = truth_of_history(&mut draw, &events, volc, sims, &mut rng);
        let shown = vec![volc; events.len()];
        let seen = [Seen::of_order(volc, &events.iter().map(|e| e.1).collect::<Vec<_>>())];
        let want = DeckWant { db, n: 60, shown: &shown, companion: None, tilt: None, pick: None, seen: Some(&seen) };
        let n = 40_000;
        let req = request_hist(&prior, &want, volc, n, &mut rng);
        assert_same_law(label, &truth, kept, &req, n);
        let fill = prior.expected_fill(&want)[volc as usize] + shown.len() as f64;
        let (mr, sr) = mean_se(&req, n);
        assert!((fill - mr).abs() < 4.5 * sr, "{label}: expected_fill {fill:.4} against the request's {mr:.4} +- {sr:.4}");
        // the identity-blind request (ENGINE.md 140 before 140.9): every copy weighed C(D, R)
        let blind = DeckWant { db, n: 60, shown: &shown, companion: None, tilt: None, pick: None, seen: None };
        let bh = request_hist(&prior, &blind, volc, n, &mut rng);
        let ((mt, st), (mb, sb)) = (mean_se(&truth, kept), mean_se(&bh, n));
        let z = (mb - mt) / (st * st + sb * sb).sqrt();
        println!("   {label}: the identity-blind request {mb:.4} +- {sb:.4}, {z:.1} se from the truth");
        assert!(z.abs() > 8.0, "{label}: the identity-blind request is not told from the truth ({z:.1} se)");
    }
}

/// ENGINE.md 140.9, a card seen again that may be one already seen (the user's option (b)): the opponent's library
/// top seen (a Volcanic Island), the library shuffled (the viewer's knowledge: a Volcanic is somewhere in it), the top
/// seen again - a Volcanic. The knowledge counts one card (the second may be the first), and the second sighting's
/// chance given D copies is 1/53 (the listed card on top) + 52/53 x (D - 1)/59 (a free card, of the 59 the viewer does
/// not place) - proportional to 52 (D - 1) + 59. The truth by simulation (decks of the prior, shuffled, a hand of seven
/// and a library of 53, the top looked at, the library shuffled, its top looked at, kept when both are Volcanics)
/// against the request weighing it so, and against the coarse rule (the second sighting weighs nothing).
#[test]
fn a_card_seen_again_weighs_the_deck_by_the_mixture() {
    let db = cdb();
    let (_, _, prior) = delver_prior();
    let volc = db.expect_id("Volcanic Island").unwrap();
    let plain = DeckWant { db, n: 60, shown: &[], companion: None, tilt: None, pick: None, seen: None };
    let mut rng = Rng::new(0x5EEA);
    let (mut truth, mut kept) = ([0.0f64; 9], 0usize);
    for _ in 0..80 {
        for s in prior.sample_k(&plain, &[], 30_000, &mut rng) {
            let mut lib: Vec<u16> = s.deck.clone();
            rng.shuffle(&mut lib);
            let mut lib = lib.split_off(7); // the hand: the first seven
            if lib[0] != volc {
                continue;
            }
            rng.shuffle(&mut lib);
            if lib[0] != volc {
                continue;
            }
            kept += 1;
            truth[count(&s.deck, volc)] += 1.0;
        }
    }
    let shown = [volc];
    // the places: 7 in the hand (no cloud), 53 in the library (a cloud listing the Volcanic): F = 59 free cards; the
    // top in the cloud's domain of room 53 holding 1 listed card: a = 1 x 59, b = 53 - 1
    let seen = [Seen { def: volc, sights: vec![Sight { r: 0, a: 0, b: 1, search: false, grows: true }, Sight { r: 1, a: 59, b: 52, search: false, grows: false }] }];
    let want = DeckWant { db, n: 60, shown: &shown, companion: None, tilt: None, pick: None, seen: Some(&seen) };
    let n = 40_000;
    let req = request_hist(&prior, &want, volc, n, &mut rng);
    assert_same_law("a Volcanic seen, shuffled away, a Volcanic seen again", &truth, kept, &req, n);
    let fill = prior.expected_fill(&want)[volc as usize] + 1.0;
    let (mr, sr) = mean_se(&req, n);
    assert!((fill - mr).abs() < 4.5 * sr, "expected_fill {fill:.4} against the request's {mr:.4} +- {sr:.4}");
    // the coarse rule (ENGINE.md 140.9 before the user's option (b)): the second sighting weighs nothing
    let coarse = [Seen::of_order(volc, &[false])];
    let cw = DeckWant { db, n: 60, shown: &shown, companion: None, tilt: None, pick: None, seen: Some(&coarse) };
    let ch = request_hist(&prior, &cw, volc, n, &mut rng);
    let ((mt, st), (mc, sc)) = (mean_se(&truth, kept), mean_se(&ch, n));
    let z = (mc - mt) / (st * st + sc * sc).sqrt();
    println!("   the coarse rule: {mc:.4} +- {sc:.4}, {z:.1} se from the truth");
    assert!(z.abs() > 6.0, "the coarse rule is not told from the truth ({z:.1} se)");
    // the table prior weighs it the same way (the EoE table, a Forest seen, shuffled away, a Forest seen again)
    let edb = CardDb::eoe();
    let tp = TablePrior::of(edb);
    let forest = edb.id("Forest").unwrap();
    let tplain = DeckWant { db: edb, n: 40, shown: &[], companion: None, tilt: None, pick: None, seen: None };
    let (mut ttruth, mut tkept) = ([0.0f64; 9], 0usize);
    for _ in 0..2_000_000 {
        let s = tp.sample(&tplain, &mut rng);
        let mut lib = s.deck.clone();
        rng.shuffle(&mut lib);
        let mut lib = lib.split_off(7);
        if lib[0] != forest {
            continue;
        }
        rng.shuffle(&mut lib);
        if lib[0] != forest {
            continue;
        }
        tkept += 1;
        ttruth[count(&s.deck, forest)] += 1.0;
    }
    // 40 cards: 7 in the hand, 33 in the library: F = 39; room 33, one listed: a = 39, b = 32
    let tseen = [Seen { def: forest, sights: vec![Sight { r: 0, a: 0, b: 1, search: false, grows: true }, Sight { r: 1, a: 39, b: 32, search: false, grows: false }] }];
    let tshown = [forest];
    let tw = DeckWant { db: edb, n: 40, shown: &tshown, companion: None, tilt: None, pick: None, seen: Some(&tseen) };
    let treq = request_hist(&*tp, &tw, forest, n, &mut rng);
    assert_same_law("table prior: a Forest seen, shuffled away, a Forest seen again", &ttruth, tkept, &treq, n);
    let tfill = tp.expected_fill(&tw)[forest as usize] + 1.0;
    let (tmr, tsr) = mean_se(&treq, n);
    assert!((tfill - tmr).abs() < 4.5 * tsr, "table expected_fill {tfill:.4} against the request's {tmr:.4}");
}

/// The knowledge layer keeps a card seen again with its terms (ENGINE.md 140.9): P0's Mishra's Bauble looks at P1's
/// top card (a Volcanic Island: one more card, outside every cloud), P1's Scalding Tarn finds an Island and shuffles
/// (P0's Volcanic now somewhere in the library), P0's second Bauble looks at the top again (a Volcanic: it may be the
/// one seen). (A look at a library card its owner doesn't know is not remembered, ENGINE.md 10: P1's own Baubles look
/// first.) The second's terms: P1's places for P0 are the hand's seven and the library's two, the library a cloud of
/// room 2 listing one Volcanic, so F = 8, a = 1 x 8, b = 2 - 1; R had one Volcanic.
#[test]
fn the_knowledge_weighs_a_card_seen_again() {
    use engine::db::AbilitySlot;
    use engine::testkit::Scenario;
    use engine::{Choice, DecisionKind, Game, Step, Target, Zone};
    fn settle(g: &mut Game, prefer: impl Fn(&Game) -> Option<Choice>) {
        for _ in 0..300 {
            let Some(d) = g.pending_decision() else { return };
            if d.kind == DecisionKind::Priority {
                if g.stack().is_empty() {
                    return;
                }
                g.pass();
                continue;
            }
            let c: Choice = prefer(g).filter(|&c| g.has_option(c)).unwrap_or(d.options[0].choice);
            g.choose(c);
        }
        panic!("settle: no progress");
    }
    let db = cdb();
    let id = |s: &str| db.expect_id(s).unwrap();
    let mut g = Scenario::new(db)
        .spec(|s| {
            s.auto_single = false;
            s.hidden_decks = true;
            s.deck_clouds = true;
        })
        .battlefield(0, &["Mishra's Bauble", "Mishra's Bauble"])
        .library(0, &["Island"; 10])
        .battlefield(1, &["Scalding Tarn", "Mishra's Bauble", "Mishra's Bauble"])
        .hand(1, &["Brainstorm", "Ponder", "Daze", "Lightning Bolt", "Force of Will", "Wasteland", "Unholy Heat"])
        .library(1, &["Volcanic Island", "Island", "Volcanic Island"])
        .at(Step::Main1, 0)
        .start();
    // P1 looks at its own top card (P0 passes priority to it), then P0 does
    let own_look = |g: &mut Game| {
        g.pass();
        assert_eq!(g.turn().priority, 1);
        g.choose(Choice::Ability(g.card(1, "Mishra's Bauble", Zone::Battlefield), AbilitySlot::Activated(0)));
        settle(g, |_| Some(Choice::Target(Target::Player(1))));
        assert_eq!(g.turn().priority, 0);
    };
    own_look(&mut g);
    let b1 = g.card(0, "Mishra's Bauble", Zone::Battlefield);
    g.choose(Choice::Ability(b1, AbilitySlot::Activated(0)));
    settle(&mut g, |_| Some(Choice::Target(Target::Player(1))));
    let top = *g.player(1).library.last().unwrap();
    assert!(g.knows(0, top) && g.obj(top).def == id("Volcanic Island"), "P0 saw P1's top Volcanic
{}", g.log_lines().join("
"));
    // P1 cracks the Tarn for the Island (P0 passes priority to it)
    g.pass();
    assert_eq!(g.turn().priority, 1);
    g.choose(Choice::Ability(g.card(1, "Scalding Tarn", Zone::Battlefield), AbilitySlot::Activated(0)));
    settle(&mut g, |_| Some(Choice::Def(id("Island"))));
    assert_eq!(g.player(1).library.len(), 2);
    assert_eq!(g.turn().priority, 0);
    own_look(&mut g);
    let b2 = g.card(0, "Mishra's Bauble", Zone::Battlefield);
    g.choose(Choice::Ability(b2, AbilitySlot::Activated(0)));
    settle(&mut g, |_| Some(Choice::Target(Target::Player(1))));
    let v: Vec<_> = g.sightings().iter().filter(|x| x.viewer == 0 && x.owner == 1).map(|x| (x.def, x.grows, x.searched, x.a, x.b, x.x)).collect();
    let volc = id("Volcanic Island");
    assert_eq!(v.first(), Some(&(volc, true, false, 0, 1, 0)), "the first look: one more card, outside every cloud
{v:?}");
    assert_eq!(v.last(), Some(&(volc, false, false, 8, 1, 0)), "the second look: a listed card seen again, a = 8, b = 1
{v:?}");
}

/// The table prior (ENGINE.md 140.9) given a search's find: a fill of independent draws is not the posterior of a
/// find (it weighs a deck by [D > j], not D - j), so a found definition's fill comes from the exact joint law first.
/// The EoE table, Forest: a find alone and a find after one seen blind, against the truth by simulation; the
/// identity-blind request (R plus a fresh fill) off.
#[test]
fn the_table_prior_weighs_a_search_by_finding_one() {
    let db = CardDb::eoe();
    let p = TablePrior::of(db);
    let forest = db.id("Forest").unwrap();
    let plain = DeckWant { db, n: 40, shown: &[], companion: None, tilt: None, pick: None, seen: None };
    let mut draw = |n: usize, rng: &mut Rng| (0..n).map(|_| p.sample(&plain, rng)).collect::<Vec<_>>();
    for (label, events, sims) in [("a search finds a Forest", vec![(forest, true)], 60_000usize), ("one seen blind, then a search finds another", vec![(forest, false), (forest, true)], 1_200_000)] {
        let mut rng = Rng::new(0x7AB5E ^ events.len() as u64);
        let (truth, kept) = truth_of_history(&mut draw, &events, forest, sims, &mut rng);
        let shown = vec![forest; events.len()];
        let seen = [Seen::of_order(forest, &events.iter().map(|e| e.1).collect::<Vec<_>>())];
        let want = DeckWant { db, n: 40, shown: &shown, companion: None, tilt: None, pick: None, seen: Some(&seen) };
        let n = 40_000;
        let req = request_hist(&*p, &want, forest, n, &mut rng);
        assert_same_law(&format!("table prior, {label}"), &truth, kept, &req, n);
        let fill = p.expected_fill(&want)[forest as usize] + shown.len() as f64;
        let (mr, sr) = mean_se(&req, n);
        assert!((fill - mr).abs() < 4.5 * sr, "{label}: expected_fill {fill:.4} against the request's {mr:.4}");
        let blind = DeckWant { db, n: 40, shown: &shown, companion: None, tilt: None, pick: None, seen: None };
        let bh = request_hist(&*p, &blind, forest, n, &mut rng);
        let ((mt, st), (mb, sb)) = (mean_se(&truth, kept), mean_se(&bh, n));
        let z = (mb - mt) / (st * st + sb * sb).sqrt();
        println!("   table prior, {label}: the identity-blind request {mb:.4} +- {sb:.4}, {z:.1} se from the truth");
        assert!(z.abs() > 8.0, "{label}: the identity-blind request is not told from the truth ({z:.1} se)");
    }
}

/// The knowledge layer keeps how each card was seen (ENGINE.md 140.9): a fetch land's find is the owner's search's,
/// a land played from the hand is seen blind, in the order they happened; the owner's own cards are no sightings; a
/// search into the hand that is not revealed is none either.
#[test]
fn the_knowledge_keeps_how_each_card_was_seen() {
    use engine::db::AbilitySlot;
    use engine::testkit::Scenario;
    use engine::{Choice, DecisionKind, Step, Zone};
    let db = cdb();
    let id = |s: &str| db.expect_id(s).unwrap();
    let mut g = Scenario::new(db)
        .spec(|s| {
            s.auto_single = false;
            s.hidden_decks = true;
            s.deck_clouds = true;
        })
        .battlefield(1, &["Scalding Tarn"])
        .hand(1, &["Island"])
        .library(1, &["Volcanic Island", "Brainstorm", "Ponder", "Daze", "Lightning Bolt", "Force of Will"])
        .library(0, &["Island"; 10])
        .at(Step::Main1, 1)
        .start();
    assert!(g.sightings().is_empty());
    let tarn = g.card(1, "Scalding Tarn", Zone::Battlefield);
    g.choose(Choice::Ability(tarn, AbilitySlot::Activated(0)));
    g.drive_until(|g| g.kind() != Some(DecisionKind::Priority) || g.stack().is_empty());
    assert_eq!(g.kind(), Some(DecisionKind::SearchLibrary));
    g.choose(Choice::Def(id("Volcanic Island")));
    g.drive_until(|g| g.stack().is_empty() && g.kind() == Some(DecisionKind::Priority));
    let island = g.card(1, "Island", Zone::Hand);
    g.choose(Choice::Play(island));
    let v: Vec<(u8, u8, u16, bool)> = g.sightings().iter().map(|x| (x.viewer, x.owner, x.def, x.searched)).collect();
    assert_eq!(v, vec![(0, 1, id("Volcanic Island"), true), (0, 1, id("Island"), false)], "the find, then the land played");
    assert!(g.sightings()[0].at < g.sightings()[1].at);
}

/// The K-sample deal (ENGINE.md 102.8) draws its K decks of a request with `sample_k` (one table a request, ENGINE.md
/// 140), with or without a face-down pick: every deck meets the request's contract, and the decks are a function of
/// the salt and the request.
#[test]
fn the_k_decks_of_a_request_meet_it() {
    let db = cdb();
    let (_, _, prior) = delver_prior();
    let id = |s: &str| db.expect_id(s).unwrap();
    let mut shown = vec![id("Pyroblast"), id("Lightning Bolt"), id("Lightning Bolt"), id("Volcanic Island")];
    shown.sort_unstable();
    let legal: Vec<u16> = {
        let mut v: Vec<u16> = prior.support().iter().copied().filter(|&d| db.def(d).is(engine::db::types::LAND)).collect();
        v.dedup();
        v
    };
    let pw = PickWant { legal, a: 0.5, b: 1.0 };
    for pick in [None, Some(&pw)] {
        let want = DeckWant { db, n: 60, shown: &shown, companion: None, tilt: None, pick, seen: None };
        let cache = DealCache::new(32, 0x5EED);
        let decks = cache.decks(&prior, 1, &want);
        assert_eq!(decks.len(), 32);
        for dl in decks.iter() {
            let s = SampledDeck { deck: dl.deck.clone(), sideboard: dl.side.to_vec() };
            check_sample(&prior, &want, &s).unwrap();
        }
        // the same request in another cache of the same salt: the same decks
        let again = DealCache::new(32, 0x5EED).decks(&prior, 1, &want);
        assert!(decks.iter().zip(again.iter()).all(|(x, y)| x.deck == y.deck));
    }
}

/// The table prior (ENGINE.md 102.1's stub; FUZZ_HIDDEN_DECKS): its fill is independent draws (lands to round(17 n /
/// 40), spells to n), so a seen card is one of those draws and the rest are independent of it: R plus a fresh fill
/// is already the posterior of what was seen. The truth by looking agrees with the request (on 267ae603 too), and is
/// far from what conditioning on "holds a Forest" would give (E[D | D >= 1], D binomial).
#[test]
fn the_table_prior_is_the_posterior_of_the_cards_the_viewer_saw() {
    let db = CardDb::eoe();
    let p = TablePrior::of(db);
    let forest = db.id("Forest").unwrap();
    let lands = p.support().iter().filter(|&&d| db.def(d).is(engine::db::types::LAND)).count();
    let plain = DeckWant { db, n: 40, shown: &[], companion: None, tilt: None, pick: None, seen: None };
    let mut draw = |n: usize, rng: &mut Rng| (0..n).map(|_| p.sample(&plain, rng)).collect::<Vec<_>>();
    let shown = vec![forest];
    let mut rng = Rng::new(0x7AB1E);
    let (truth, kept) = truth_by_looking(&mut draw, &shown, forest, 600_000, &mut rng);
    let want = DeckWant { db, n: 40, shown: &shown, companion: None, tilt: None, pick: None, seen: None };
    let n = 40_000;
    let req = request_hist(&*p, &want, forest, n, &mut rng);
    assert_same_law("table prior, one Forest seen", &truth, kept, &req, n);
    let fill = p.expected_fill(&want)[forest as usize] + 1.0;
    let (mr, sr) = mean_se(&req, n);
    assert!((fill - mr).abs() < 4.5 * sr, "expected_fill {fill:.4} against the request's {mr:.4}");
    // conditioning on holding a Forest would give the other law: Forests ~ Binomial(17, 1 / lands), given >= 1
    let q = 1.0 / lands as f64;
    let held = 17.0 * q / (1.0 - (1.0 - q).powi(17));
    let (mt, st) = mean_se(&truth, kept);
    println!("the EoE table's {lands} supported lands: one Forest seen, {mt:.4} +- {st:.4} by looking, {held:.4} if conditioned on holding one");
    assert!((mt - held).abs() > 6.0 * st, "the test cannot tell the posterior of the sightings from the indicator's");
}

/// The table prior under a revealed Lutri (CR 702.139a; "each nonland card in your starting deck has a different
/// name"): the spells are a uniform subset of the names, the lands independent draws - each group whole, so R plus
/// the fill is still the posterior of the sightings (ENGINE.md 140) and the prior's guard against a group it would
/// only partly limit stays quiet. Every sample keeps one copy per nonland name and holds the seen cards.
#[test]
fn the_table_prior_under_lutri_keeps_its_groups_whole() {
    let cube = CardDb::cube();
    let lutri = cube.id("Lutri, the Spellchaser").unwrap();
    let p = TablePrior::of(cube);
    let spells: Vec<u16> = p.support().iter().copied().filter(|&d| !cube.def(d).is(engine::db::types::LAND) && d != lutri).collect();
    let mut rng = Rng::new(0x1A7);
    for case in 0..200 {
        let mut shown: Vec<u16> = (0..case % 9).map(|i| spells[(case * 37 + i * 101) % spells.len()]).collect();
        shown.sort_unstable();
        shown.dedup();
        let want = DeckWant { db: cube, n: 40, shown: &shown, companion: Some(lutri), tilt: None, pick: None, seen: None };
        let s = p.sample(&want, &mut rng);
        check_sample(&*p, &want, &s).unwrap();
        let mut names: Vec<&str> = s.deck.iter().filter(|&&d| !cube.def(d).is(engine::db::types::LAND)).map(|&d| cube.def(d).name.as_str()).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "a nonland name twice under Lutri");
        assert_eq!(s.sideboard, vec![lutri]);
    }
}

/// The cost of a new request of the constructed prior (ENGINE.md 140; ignored: a measurement): the K = 32 decks of
/// `DealCache::decks` (a fresh cache each time), against K separate samples (the deal before ENGINE.md 140's one table
/// a request), for no shown card and for a game-2 position's twelve.
#[test]
#[ignore]
fn constructed_request_cost() {
    let db = cdb();
    let (_, _, prior) = delver_prior();
    let id = |s: &str| db.expect_id(s).unwrap();
    let mut twelve: Vec<u16> = ["Volcanic Island", "Volcanic Island", "Polluted Delta", "Lightning Bolt", "Lightning Bolt", "Daze", "Brainstorm", "Pyroblast", "Dragon's Rage Channeler", "Wasteland", "Ponder", "Force of Will"]
        .iter()
        .map(|s| id(s))
        .collect();
    twelve.sort_unstable();
    for (what, sh) in [("no shown card", &[][..]), ("twelve shown cards", &twelve[..])] {
        let want = DeckWant { db, n: 60, shown: sh, companion: None, tilt: None, pick: None, seen: None };
        let reps = 300;
        let t = std::time::Instant::now();
        for i in 0..reps {
            std::hint::black_box(DealCache::new(32, i as u64).decks(&prior, 1, &want));
        }
        let req = t.elapsed().as_secs_f64() * 1e6 / reps as f64;
        let t = std::time::Instant::now();
        let mut rng = Rng::new(1);
        for _ in 0..reps {
            for _ in 0..32 {
                std::hint::black_box(prior.sample(&want, &mut rng));
            }
        }
        let separate = t.elapsed().as_secs_f64() * 1e6 / reps as f64;
        println!("{what}: a new request (32 decks, DealCache::decks) {req:.0} us; 32 separate samples {separate:.0} us");
    }
}

/// ENGINE.md 162: a find of a listed card when every place is listed. P1's only hidden card is its library's
/// Volcanic Island: P1 looks at it, then P0 does (Mishra's Baubles: P0's a blind sighting, one more card), P1 cracks a Scalding Tarn and
/// finds nothing (the library shuffled: P0's exact knowledge becomes a cloud over the library listing one Volcanic,
/// room 1), then cracks another and finds the Volcanic. That sighting is a listed card seen again (no new card) by
/// a search, with no free card (F = 0: the deck is R): its chance is cnt / m = 1, any deck holding R. The terms were
/// a = cnt F = 0, b = 0, which `Seen::weight` read as "no listed copy stood" on a find - [D > R], 0 for every deck;
/// the constructed prior then panicked "no deck holds what the viewer knows" (FUZZ_POOL=cross's post-sideboard match
/// 98, a Doomsday mirror: the whole 60 known, an Underground Sea found). Now a = cnt = 1, b = 0.
#[test]
fn a_find_of_a_listed_card_with_every_place_listed_weighs_any_deck_holding_r() {
    use engine::db::AbilitySlot;
    use engine::testkit::Scenario;
    use engine::{Choice, DecisionKind, Game, Step, Target, Zone};
    fn settle(g: &mut Game, prefer: impl Fn(&Game) -> Option<Choice>) {
        for _ in 0..300 {
            let Some(d) = g.pending_decision() else { return };
            if d.kind == DecisionKind::Priority {
                if g.stack().is_empty() {
                    return;
                }
                g.pass();
                continue;
            }
            let c: Choice = prefer(g).filter(|&c| g.has_option(c)).unwrap_or(d.options[0].choice);
            g.choose(c);
        }
        panic!("settle: no progress");
    }
    let db = cdb();
    let id = |s: &str| db.expect_id(s).unwrap();
    let volc = id("Volcanic Island");
    let mut g = Scenario::new(db)
        .spec(|s| {
            s.auto_single = false;
            s.hidden_decks = true;
            s.deck_clouds = true;
        })
        .battlefield(0, &["Mishra's Bauble"])
        .library(0, &["Island"; 10])
        .battlefield(1, &["Scalding Tarn", "Scalding Tarn", "Mishra's Bauble"])
        .library(1, &["Volcanic Island"])
        .at(Step::Main1, 0)
        .start();
    assert!(g.player(1).hand.is_empty(), "P1's only hidden card is its library's");
    // P1 looks at its own top card first (P0 passes priority to it): a look at a library card its owner doesn't know
    // is not remembered (ENGINE.md 10)
    g.pass();
    assert_eq!(g.turn().priority, 1);
    g.choose(Choice::Ability(g.card(1, "Mishra's Bauble", Zone::Battlefield), AbilitySlot::Activated(0)));
    settle(&mut g, |_| Some(Choice::Target(Target::Player(1))));
    assert_eq!(g.turn().priority, 0);
    let bauble = g.card(0, "Mishra's Bauble", Zone::Battlefield);
    g.choose(Choice::Ability(bauble, AbilitySlot::Activated(0)));
    settle(&mut g, |_| Some(Choice::Target(Target::Player(1))));
    let top = *g.player(1).library.last().unwrap();
    assert!(g.knows(0, top), "P0 saw P1's Volcanic\n{}", g.log_lines().join("\n"));
    // P1 cracks a Tarn and finds nothing (P0 passes priority to it): the library is shuffled
    let crack = |g: &mut Game, answer: Choice| {
        g.pass();
        assert_eq!(g.turn().priority, 1);
        g.choose(Choice::Ability(g.card(1, "Scalding Tarn", Zone::Battlefield), AbilitySlot::Activated(0)));
        settle(g, |g| (g.kind() == Some(DecisionKind::SearchLibrary)).then_some(answer));
    };
    crack(&mut g, Choice::Pass);
    assert_eq!(g.player(1).library.len(), 1);
    assert!(!g.knows(0, top), "the shuffle: P0 knows a Volcanic is listed in the library, not which card\n{}", g.log_lines().join("\n"));
    crack(&mut g, Choice::Def(volc));
    assert!(g.player(1).library.is_empty(), "P1 found its Volcanic\n{}", g.log_lines().join("\n"));
    let v: Vec<_> = g.sightings().iter().filter(|x| x.viewer == 0 && x.owner == 1).map(|x| (x.def, x.grows, x.searched, x.a, x.b, x.x)).collect();
    assert_eq!(v, vec![(volc, true, false, 0, 1, 0), (volc, false, true, 1, 0, 0)], "the look (one more card, outside every cloud), then the find of the listed card with F = 0");
    // the request's sightings (as `MtgAz::seen_of` builds them: r = the grown sightings before it + x): a deck with
    // the one Volcanic seen weighs 1, and so does one with more
    let mut sights = Vec::new();
    for x in g.sightings().iter().filter(|x| x.viewer == 0 && x.owner == 1) {
        let r = sights.iter().filter(|s: &&Sight| s.grows).count() as i32 + x.x;
        sights.push(Sight { r, a: x.a, b: x.b, search: x.searched, grows: x.grows });
    }
    let seen = Seen { def: volc, sights };
    assert_eq!((seen.weight(0), seen.weight(1), seen.weight(2)), (0.0, 1.0, 2.0), "D = 0 breaks R; the look weighs D, the find 1");
}

/// ENGINE.md 162, the request side: the Delver 75's whole main known (R = the 60: no free card) and a listed card's
/// find among the sightings with the terms `Game::sight_terms` now gives it (a = cnt, b = 0): the constructed prior
/// draws the main, the only deck holding R. With the old terms (a = 0) every s weighed 0 and the draw panicked.
#[test]
fn the_constructed_prior_draws_a_known_60_after_a_listed_card_s_find() {
    let db = cdb();
    let (main, _, prior) = delver_prior();
    let id = |s: &str| db.expect_id(s).unwrap();
    let volc = id("Volcanic Island");
    let mut shown = main.clone();
    shown.sort_unstable();
    let r = count(&shown, volc) as i32;
    // each copy seen blind as one more card, then one of them found again while listed (no new card)
    let mut sights: Vec<Sight> = (0..r).map(|j| Sight { r: j, a: 0, b: 1, search: false, grows: true }).collect();
    sights.push(Sight { r, a: 1, b: 0, search: true, grows: false });
    let mut old = sights.clone();
    old.last_mut().unwrap().a = 0;
    let seen = [Seen { def: volc, sights }];
    // (the old terms weigh the only deck holding R 0: the find asked a copy past R)
    assert_eq!(sighting_weight(&shown, &shown, Some(&[Seen { def: volc, sights: old }])), 0.0);
    assert!(sighting_weight(&shown, &shown, Some(&seen)) > 0.0);
    let want = DeckWant { db, n: 60, shown: &shown, companion: None, tilt: None, pick: None, seen: Some(&seen) };
    let mut rng = Rng::new(162);
    for _ in 0..8 {
        let mut d = prior.sample(&want, &mut rng).deck;
        d.sort_unstable();
        assert_eq!(d, shown, "the only deck holding R is the main");
    }
    let cache = DealCache::new(4, 0x162);
    assert!(cache.decks(&prior, 1, &want).iter().all(|x| {
        let mut d = x.deck.clone();
        d.sort_unstable();
        d == shown
    }));
}

// ---- The sealed prior as a stated model (ENGINE.md 277) ----

/// A tiny stated sealed model (ENGINE.md 277): cards 1-4 from two slot kinds (two slots of {1, 2, 3}, 1 and 3 equally likely; one of {2, 4}),
/// basics 10 and 11, two plans, a deck of 4 cards with 0 to 3 pool cards.
fn tiny_model() -> engine::az::sealed::stated::Model {
    use engine::az::sealed::stated::{Kind, Model, Plan};
    let kinds = vec![Kind { m: 2, q: vec![(1, 0.4), (2, 0.2), (3, 0.4)] }, Kind { m: 1, q: vec![(2, 0.4), (4, 0.6)] }];
    let a = |x: [f64; 4]| -> Vec<f64> {
        let mut v = vec![0.0; 12];
        v[1..5].copy_from_slice(&x);
        v
    };
    let plans = vec![
        Plan { name: "p0".into(), pi: 0.6, a: a([0.9, 0.5, 0.0, 0.7]), beta: vec![0.7, 0.3] },
        Plan { name: "p1".into(), pi: 0.4, a: a([0.2, 0.6, 0.8, 0.5]), beta: vec![0.2, 0.8] },
    ];
    Model::new(kinds, vec![10, 11], plans, vec![0.1, 0.3, 0.4, 0.2], 12).unwrap()
}

/// The tiny model's exact posterior law by enumeration (ENGINE.md 277.4): every (plan, pool, in-flags, basics) with
/// its probability pi(c) rho(P) / N_c(P) prod_slots q (a or 1 - a) Mult(B; beta), times the sightings' likelihood
/// (`lik(d, D)`) and the tilt per deck copy; returned by (plan, deck, sideboard), normalized.
fn tiny_exact(lik: &dyn Fn(u16, usize) -> f64, tilt: &dyn Fn(u16) -> f64) -> Vec<((usize, Vec<u16>, Vec<u16>), f64)> {
    let model = tiny_model();
    let n = 4usize;
    let slots: Vec<Vec<(u16, f64)>> = vec![vec![(1, 0.4), (2, 0.2), (3, 0.4)], vec![(1, 0.4), (2, 0.2), (3, 0.4)], vec![(2, 0.4), (4, 0.6)]];
    let fact = |k: usize| (1..=k).fold(1.0, |a, i| a * i as f64);
    let mut out: std::collections::BTreeMap<(usize, Vec<u16>, Vec<u16>), f64> = Default::default();
    for (c, plan) in model.plans().iter().enumerate() {
        // N_c(P): the untilted chance of P pool copies in the deck
        let mut norm = [0.0f64; 4];
        let outcomes = |s: &Vec<(u16, f64)>| -> Vec<(u16, bool, f64)> { s.iter().flat_map(|&(d, q)| [(d, true, q * plan.a[d as usize]), (d, false, q * (1.0 - plan.a[d as usize]))]).collect() };
        let all: Vec<Vec<(u16, bool, f64)>> = slots.iter().map(outcomes).collect();
        for x in &all[0] {
            for y in &all[1] {
                for z in &all[2] {
                    norm[[x, y, z].iter().filter(|o| o.1).count()] += x.2 * y.2 * z.2;
                }
            }
        }
        for x in &all[0] {
            for y in &all[1] {
                for z in &all[2] {
                    let os = [x, y, z];
                    let p = os.iter().filter(|o| o.1).count();
                    if p > n || norm[p] == 0.0 {
                        continue;
                    }
                    let w_pool = plan.pi * model.size()[p] / norm[p] * x.2 * y.2 * z.2;
                    let b = n - p;
                    for k0 in 0..=b {
                        let k1 = b - k0;
                        let mult = fact(b) / (fact(k0) * fact(k1)) * plan.beta[0].powi(k0 as i32) * plan.beta[1].powi(k1 as i32);
                        let mut deck: Vec<u16> = os.iter().filter(|o| o.1).map(|o| o.0).collect();
                        deck.extend(std::iter::repeat_n(10, k0));
                        deck.extend(std::iter::repeat_n(11, k1));
                        deck.sort_unstable();
                        let mut side: Vec<u16> = os.iter().filter(|o| !o.1).map(|o| o.0).collect();
                        side.sort_unstable();
                        let mut w = w_pool * mult;
                        for d in [1u16, 2, 3, 4, 10, 11] {
                            let cnt = count(&deck, d);
                            w *= lik(d, cnt) * tilt(d).powi(cnt as i32);
                        }
                        if w > 0.0 {
                            *out.entry((c, deck, side)).or_default() += w;
                        }
                    }
                }
            }
        }
    }
    let z: f64 = out.values().sum();
    out.into_iter().map(|(k, v)| (k, v / z)).collect()
}

/// The stated sealed prior's request deals the exact posterior of the seen cards (ENGINE.md 277.8): on a model small
/// enough to list every (plan, pool, deck), the request's draws (deck, sideboard and plan) against the enumerated
/// P(pool, deck) prod_i W_i(D_i) x the tilt per deck copy - chi-square over every outcome - with cards seen blind
/// (C(D, R)), corrected definitions (a find's indicator, cards seen again as an exact W and as a mixture of
/// designations, 140.9 and 277.5), a seen basic, with and
/// without a tilt; the plan weights and `expected_fill` equal to the exact marginals (1e-9).
#[test]
fn a_small_sealed_model_deals_the_exact_posterior_of_the_seen_cards() {
    use engine::az::hidden_decks::{Seen, Sight};
    use engine::az::sealed::stated::{seen_again_mix, Like, RDef};
    let model = tiny_model();
    let binom = |n: usize, k: usize| -> f64 { if k > n { 0.0 } else { (0..k).fold(1.0, |a, i| a * (n - i) as f64 / (i + 1) as f64) } };
    // the cases: (label, R, tilt)
    let blind = |r: Vec<(u16, usize)>| -> Vec<RDef> { r.into_iter().map(|(def, r)| RDef { def, r, like: Like::Blind }).collect() };
    let tilt_on = |d: u16| -> f64 { match d { 1 => 2.5, 3 => 0.3, 11 => 1.7, _ => 1.0 } };
    let none = |_: u16| 1.0;
    // a corrected definition: card 2 seen once, then found by a search (W(D) = D [D >= 2]: one blind, a find); basic 11
    // seen once as a card seen again (W(D) = 2 (D - 1) + 3 for D >= 1)
    let corr2: Vec<f64> = (0..=4).map(|d| if d >= 2 { d as f64 } else { 0.0 }).collect();
    let corr11: Vec<f64> = (0..=4).map(|d| if d >= 1 { 2.0 * (d as f64 - 1.0) + 3.0 } else { 0.0 }).collect();
    // seen again (ENGINE.md 277.5): a 1 seen blind, then seen again (b 3, a 2: W(D) = D (3 (D - 1) + 2)); a 2 seen blind
    // twice and seen again twice (W(D) = D (D - 1) (2 (D - 2) + 1) (D - 1 + 4)): the mixtures of designations
    let s1 = Seen { def: 1, sights: vec![Sight { r: 0, a: 0, b: 1, search: false, grows: true }, Sight { r: 1, a: 2, b: 3, search: false, grows: false }] };
    let s2 = Seen {
        def: 2,
        sights: vec![
            Sight { r: 0, a: 0, b: 1, search: false, grows: true },
            Sight { r: 1, a: 1, b: 2, search: false, grows: false },
            Sight { r: 1, a: 0, b: 1, search: false, grows: true },
            Sight { r: 2, a: 4, b: 1, search: false, grows: false },
        ],
    };
    let mix = |s: &Seen, r: usize| -> RDef { RDef { def: s.def, r, like: Like::Mix(seen_again_mix(r, &s.seen_again_factors(r).expect("a seen-again shape"))) } };
    let as_exact = |s: &Seen, r: usize| -> Vec<f64> { (0..=4).map(|d| if d < r { 0.0 } else { s.weight(d as u8) }).collect() };
    let cases: Vec<(&str, Vec<RDef>, bool)> = vec![
        ("nothing seen", vec![], false),
        ("a 2 and a basic 10 seen blind", blind(vec![(2, 1), (10, 1)]), false),
        ("two 1s seen blind, tilted", blind(vec![(1, 2)]), true),
        ("a 3 and a 4 seen blind, tilted", blind(vec![(3, 1), (4, 1)]), true),
        // (1 and 3 have the same slot odds: one class, ENGINE.md 277.4)
        ("a 1 and a 3 seen blind", blind(vec![(1, 1), (3, 1)]), false),
        ("a 1 and a 3 seen blind, tilted", blind(vec![(1, 1), (3, 1)]), true),
        (
            "corrected: a 2 seen then found, an 11 seen again; a 1 blind",
            vec![RDef { def: 1, r: 1, like: Like::Blind }, RDef { def: 2, r: 1, like: Like::Exact(corr2.clone()) }, RDef { def: 11, r: 1, like: Like::Exact(corr11.clone()) }],
            false,
        ),
        (
            "corrected, tilted",
            vec![RDef { def: 2, r: 1, like: Like::Exact(corr2.clone()) }, RDef { def: 11, r: 1, like: Like::Exact(corr11.clone()) }],
            true,
        ),
        ("seen again: a 1 (mixture), a 3 blind", vec![mix(&s1, 1), RDef { def: 3, r: 1, like: Like::Blind }], false),
        ("seen again, tilted: a 1 (mixture), two 2s (mixture)", vec![mix(&s1, 1), mix(&s2, 2)], true),
        ("seen again beside an exact W: a 1 (mixture), a 2 found (exact)", vec![mix(&s1, 1), RDef { def: 2, r: 1, like: Like::Exact(corr2.clone()) }], true),
        (
            "two exact classes (a 2 and a 4 held) and a 1 seen again, tilted",
            vec![mix(&s1, 1), RDef { def: 2, r: 1, like: Like::Exact(vec![0.0, 1.0, 1.0, 1.0, 1.0]) }, RDef { def: 4, r: 1, like: Like::Exact(vec![0.0, 1.0, 1.0, 1.0, 1.0]) }],
            true,
        ),
        ("two exact classes (a 2 found, a 4 held)", vec![RDef { def: 2, r: 1, like: Like::Exact(corr2.clone()) }, RDef { def: 4, r: 1, like: Like::Exact(vec![0.0, 1.0, 1.0, 1.0, 1.0]) }], false),
        ("a basic seen again (mixture)", vec![RDef { def: 11, r: 1, like: Like::Mix(seen_again_mix(1, &[(0.0, 1.0), (3.0, 2.0)])) }], false),
    ];
    // the mixtures' W, straight from the sightings (independent of the mixture's arithmetic)
    let w_of: std::collections::BTreeMap<u16, Vec<f64>> =
        [(1u16, as_exact(&s1, 1)), (2, as_exact(&s2, 2)), (11, (0..=4).map(|d| if d >= 1 { d as f64 * (3.0 * (d as f64 - 1.0) + 2.0) } else { 0.0 }).collect())].into_iter().collect();
    let mut rng = Rng::new(277);
    for (label, rdefs, tilted) in cases {
        let lik = |d: u16, cnt: usize| -> f64 {
            match rdefs.iter().find(|x| x.def == d) {
                None => 1.0,
                Some(RDef { r, like: Like::Blind, .. }) => binom(cnt, *r),
                Some(RDef { like: Like::Mix(_), .. }) => w_of[&d][cnt],
                Some(RDef { like: Like::Exact(w), .. }) => w.get(cnt).copied().unwrap_or(0.0),
            }
        };
        let tilt: &dyn Fn(u16) -> f64 = if tilted { &tilt_on } else { &none };
        let exact = tiny_exact(&lik, tilt);
        let q = model.request(4, &rdefs, if tilted { Some(&tilt_on) } else { None });
        // the plan weights
        for (c, w) in q.plan_weights() {
            let e: f64 = exact.iter().filter(|x| x.0 .0 == c).map(|x| x.1).sum();
            assert!((w - e).abs() < 1e-9, "{label}: plan {c} weighs {w}, exactly {e}");
        }
        // expected_fill: E[D_d] - R_d
        let fill = q.expected_fill();
        for d in [1u16, 2, 3, 4, 10, 11] {
            let r = rdefs.iter().find(|x| x.def == d).map_or(0, |x| x.r) as f64;
            let e: f64 = exact.iter().map(|x| x.1 * (count(&x.0 .1, d) as f64 - r)).sum();
            assert!((fill[d as usize] - e).abs() < 1e-9, "{label}: card {d} fills {}, exactly {e}", fill[d as usize]);
        }
        // the draws' law, outcome by outcome
        let n = 200_000usize;
        let mut hist: std::collections::BTreeMap<(usize, Vec<u16>, Vec<u16>), usize> = Default::default();
        for _ in 0..n {
            let s = q.draw(&mut rng);
            *hist.entry((s.plan, s.deck, s.sideboard)).or_default() += 1;
        }
        let (mut chi2, mut df, mut worst) = (0.0f64, 0usize, 0.0f64);
        let (mut small_e, mut small_o) = (0.0, 0.0);
        for (k, p) in &exact {
            let o = hist.remove(k).unwrap_or(0) as f64;
            let e = p * n as f64;
            if e < 5.0 {
                small_e += e;
                small_o += o;
                continue;
            }
            chi2 += (o - e) * (o - e) / e;
            df += 1;
            worst = worst.max((o - e).abs() / (e * (1.0 - p)).sqrt());
        }
        assert!(hist.is_empty(), "{label}: draws outside the exact support: {:?}", hist.keys().take(3).collect::<Vec<_>>());
        if small_e > 0.0 {
            chi2 += (small_o - small_e) * (small_o - small_e) / small_e;
            df += 1;
        }
        let df = df.saturating_sub(1).max(1) as f64;
        println!("{label}: {} outcomes, chi-square {chi2:.1} on {df} df, worst {worst:.2} se", exact.len());
        assert!(chi2 < df + 5.0 * (2.0 * df).sqrt() && worst < 4.5, "{label}: chi-square {chi2} on {df}, worst {worst} se");
    }
}
