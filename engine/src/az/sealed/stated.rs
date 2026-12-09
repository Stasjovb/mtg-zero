//! The sealed prior as a stated model, sampled exactly (docs/ENGINE.md 277): the opponent's hidden sealed deck
//! given the cards the viewer saw, P(pool, deck | saw R) under a model simple enough to condition in closed form.
//!
//! **The model** ([`Model`]), for a deck of public size n:
//!
//! 1. a plan c ~ pi (a colour plan: its inclusion rates `a`, its basic land shares `beta`);
//! 2. a size P ~ rho over 0..=min(n, rho's last), the pairs (c, P) restricted to those the plan can make
//!    (N_c(P) > 0, below);
//! 3. **the pool**: each of a kind's `m` slots draws a card d independently with probability q(d) (the collation's
//!    slot odds, its printings, no print-run correlation);
//! 4. **the deck given pool and plan**: each pool copy of d is in the deck independently with probability a_d(c),
//!    and (pool, in-flags) is conditioned on exactly P copies in the deck: the joint, so its law is
//!    prod_slots q(d) (a_d or 1 - a_d) [P in] / N_c(P), N_c(P) = [x^P] prod_kinds (1 - p_k + p_k x)^m_k with
//!    p_k = sum_d q_k(d) a_d(c); the out copies are the sideboard;
//! 5. **the basics**: B = n - P basic lands, multinomial over the basic types with shares beta(c).
//!
//! **Conditioning on the sightings, exactly.** The posterior is that law times the sightings' likelihood prod_i
//! W_i(D_i) (D_i the deck's copies of i: C(D_i, R_i) for cards seen blind, ENGINE.md 140; the search's and seen-again
//! weights of 140.9 otherwise), times the deck reader's tilt prod_d t_d per deck copy (an exponential tilt: a per-copy
//! odds factor on "in the deck"). With the slots independent, C(D_i, R_i) counts the ways to designate R_i of the
//! slots holding an in-deck i as the seen ones; summing over the designations instead, R's copies occupy u_k slots of
//! each kind k, weighed by prod_k (m_k)_{u_k} prod_{i,k} (q_k(i) a_i t_i)^{v_ik} / v_ik! (v_ik: i's copies in kind
//! k, sum_k v_ik = R_i, sum_i v_ik = u_k), and the other m_k - u_k slots of each kind are fresh draws - R forced in
//! plus a fresh fill whose in-deck count makes up P. A card seen blind and then seen again has W_i(D) = sum_j c_j
//! C(D, R_i + j) with every c_j >= 0 ([`seen_again_mix`]): a mixture of designations of R_i + j copies, the fill
//! holding the card as before. Any other W (a find beyond the copies seen, a held copy: [D >= R] shapes no
//! non-negative mixture of C(D, s) makes) is designated with all its D in-deck copies, weighed W_i(D) (a t)^D, and
//! the fresh fill holds none of it in the deck. The sum over the designations is a table over the occupancy u (`a_table`), the fill
//! a product of binomials per kind truncated at the deck's pool-card count, and the basics a product of five
//! generating functions; every sum is finite and exact, every draw from its exact conditional law, in bounded time.
//!
//! The model's parameters for EoE come from `data/sealed/eoe_deck_prior.json` (`mtgz/sealed/deck_prior_fit.py`: our
//! own self-play decks only) and the collation's slot tables (`collation::slot_kinds`).

use std::collections::{BTreeMap, HashMap};

use crate::ids::DefId;
use crate::rng::Rng;

/// A kind of booster slot: `m` slots, each drawing card `d` with probability `q` (sorted by card, positive,
/// summing to 1).
#[derive(Clone, Debug)]
pub struct Kind {
    pub m: usize,
    pub q: Vec<(DefId, f64)>,
}

/// A colour plan: its prior weight, the inclusion rate of each card definition (indexed by `DefId`; in [0, 1]),
/// and the basic land shares (one per [`Model`] basic, summing to 1).
#[derive(Clone, Debug)]
pub struct Plan {
    pub name: String,
    pub pi: f64,
    pub a: Vec<f64>,
    pub beta: Vec<f64>,
}

/// A card definition of R as the request weighs it: `r` copies seen, with the likelihood W(D) of its sightings, D
/// the deck's copies (ENGINE.md 140, 140.9).
#[derive(Clone, Debug)]
pub struct RDef {
    pub def: DefId,
    pub r: usize,
    pub like: Like,
}

/// The likelihood W(D) of a definition's sightings (up to a factor of the request alone).
#[derive(Clone, Debug)]
pub enum Like {
    /// Every copy seen blind: W(D) = C(D, r).
    Blind,
    /// W(D) = sum_j c[j] C(D, r + j), every c[j] >= 0 (cards seen blind, then seen again: `seen_again_mix`).
    Mix(Vec<f64>),
    /// Any other: W(D) = w[D] for D in 0..w.len() (0 beyond it; 0 below r).
    Exact(Vec<f64>),
}

/// The stated model (module docs).
pub struct Model {
    kinds: Vec<Kind>,
    basics: Vec<DefId>,
    plans: Vec<Plan>,
    size: Vec<f64>,
    n_defs: usize,
    /// Per card definition, its probability in each kind (None: no slot draws it).
    qd: Vec<Option<Vec<f64>>>,
    /// Per plan: N_c(P) for P = 0..=sum m (the untilted chance of P pool copies in the deck).
    norm: Vec<Vec<f64>>,
    /// The kinds in the first factor of the fill's product (the two largest), the rest in the second.
    big: Vec<usize>,
    small: Vec<usize>,
}

/// C(n, k) as a float.
fn binom(n: usize, k: usize) -> f64 {
    if k > n {
        return 0.0;
    }
    (0..k).fold(1.0, |a, i| a * (n - i) as f64 / (i + 1) as f64)
}

/// x^k by repeated multiplication (exactly rounded steps: no libm).
fn pow(x: f64, k: usize) -> f64 {
    let mut r = 1.0;
    for _ in 0..k {
        r *= x;
    }
    r
}

fn fact(n: usize) -> f64 {
    (1..=n).fold(1.0, |a, i| a * i as f64)
}

/// The product of two polynomials, truncated to degree `deg`.
fn mul(a: &[f64], b: &[f64], deg: usize) -> Vec<f64> {
    let mut out = vec![0.0; (a.len() + b.len()).saturating_sub(1).min(deg + 1)];
    for (i, &x) in a.iter().enumerate() {
        if x == 0.0 || i > deg {
            continue;
        }
        for (j, &y) in b.iter().enumerate() {
            if i + j > deg {
                break;
            }
            out[i + j] += x * y;
        }
    }
    out
}

/// A uniform in [0, 1).
fn unit(rng: &mut Rng) -> f64 {
    (rng.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}

/// An index with probability proportional to `w` (non-negative, some positive).
fn pick(rng: &mut Rng, w: &[f64], what: &str) -> usize {
    let tot: f64 = w.iter().sum();
    assert!(tot > 0.0 && tot.is_finite(), "the stated sealed prior: no weight to draw {what} from ({tot})");
    let mut x = unit(rng) * tot;
    let mut last = 0;
    for (i, &q) in w.iter().enumerate() {
        if q > 0.0 {
            last = i;
            if x < q {
                return i;
            }
            x -= q;
        }
    }
    last
}

/// An index of a cumulative table (`cum` increasing, last the total).
fn pick_cum(rng: &mut Rng, cum: &[f64]) -> usize {
    let tot = *cum.last().expect("a non-empty table");
    let x = unit(rng) * tot;
    cum.partition_point(|&c| c <= x).min(cum.len() - 1)
}

const BITS: u32 = 8;

fn get(u: u64, k: usize) -> usize {
    ((u >> (BITS * k as u32)) & 0xFF) as usize
}

fn add(u: u64, k: usize, v: usize) -> u64 {
    u + ((v as u64) << (BITS * k as u32))
}

fn total(u: u64, n: usize) -> usize {
    (0..n).map(|k| get(u, k)).sum()
}

/// Every split v of `s` copies over the kinds `ks` (each at most `cap[k]`), with prod_k q_k^v_k / v_k!: `f(v, w)`.
fn splits(ks: &[(usize, f64)], s: usize, cap: &dyn Fn(usize) -> usize, f: &mut dyn FnMut(&[usize], f64)) {
    fn go(ks: &[(usize, f64)], i: usize, left: usize, cap: &dyn Fn(usize) -> usize, v: &mut Vec<usize>, w: f64, f: &mut dyn FnMut(&[usize], f64)) {
        if i + 1 == ks.len() {
            let (k, q) = ks[i];
            if left <= cap(k) {
                v.push(left);
                f(v, w * pow(q, left) / fact(left));
                v.pop();
            }
            return;
        }
        let (k, q) = ks[i];
        let mut qp = 1.0;
        for x in 0..=left.min(cap(k)) {
            v.push(x);
            go(ks, i + 1, left - x, cap, v, w * qp / fact(x), f);
            v.pop();
            qp *= q;
        }
    }
    if ks.is_empty() {
        if s == 0 {
            f(&[], 1.0);
        }
        return;
    }
    go(ks, 0, s, cap, &mut Vec::new(), 1.0, f);
}

impl Model {
    /// A model from its parts (checked: loud errors).
    pub fn new(kinds: Vec<Kind>, basics: Vec<DefId>, plans: Vec<Plan>, size: Vec<f64>, n_defs: usize) -> Result<Model, String> {
        if kinds.is_empty() || kinds.len() > 8 {
            return Err(format!("the stated sealed prior: {} slot kinds (1..=8)", kinds.len()));
        }
        let mut qd: Vec<Option<Vec<f64>>> = vec![None; n_defs];
        for (k, kind) in kinds.iter().enumerate() {
            if kind.m == 0 || kind.m > 255 {
                return Err(format!("slot kind {k}: {} slots", kind.m));
            }
            let s: f64 = kind.q.iter().map(|x| x.1).sum();
            if (s - 1.0).abs() > 1e-9 || kind.q.iter().any(|x| !(x.1 > 0.0)) || kind.q.windows(2).any(|w| w[0].0 >= w[1].0) {
                return Err(format!("slot kind {k}: its probabilities must be positive, sorted by card and sum to 1 (sum {s})"));
            }
            for &(d, p) in &kind.q {
                if d as usize >= n_defs || basics.contains(&d) {
                    return Err(format!("slot kind {k}: card {d} outside the table or a basic land"));
                }
                qd[d as usize].get_or_insert_with(|| vec![0.0; kinds.len()])[k] = p;
            }
        }
        if plans.is_empty() || plans.iter().map(|p| p.pi).sum::<f64>() <= 0.0 {
            return Err("the stated sealed prior: no plan with a positive prior".into());
        }
        for p in &plans {
            if !(p.pi >= 0.0) || p.a.len() != n_defs || p.a.iter().any(|a| !(0.0..=1.0).contains(a)) {
                return Err(format!("plan {}: pi {} and rates in [0, 1] for every card", p.name, p.pi));
            }
            let bs: f64 = p.beta.iter().sum();
            if p.beta.len() != basics.len() || p.beta.iter().any(|b| !(*b >= 0.0)) || (bs - 1.0).abs() > 1e-9 {
                return Err(format!("plan {}: basic shares must be one per basic land and sum to 1", p.name));
            }
        }
        if size.is_empty() || size.iter().any(|s| !(*s >= 0.0)) || size.iter().sum::<f64>() <= 0.0 {
            return Err("the stated sealed prior: the size distribution".into());
        }
        let tot_m: usize = kinds.iter().map(|k| k.m).sum();

        let mut norm = Vec::new();
        for p in &plans {
            let pk: Vec<f64> = kinds.iter().map(|k| k.q.iter().map(|&(d, q)| q * p.a[d as usize]).sum()).collect();
            let mut poly = vec![1.0];
            for (k, kind) in kinds.iter().enumerate() {
                let b: Vec<f64> = (0..=kind.m).map(|j| binom(kind.m, j) * pow(pk[k], j) * pow(1.0 - pk[k], kind.m - j)).collect();
                poly = mul(&poly, &b, tot_m);
            }

            norm.push(poly);
        }
        let mut order: Vec<usize> = (0..kinds.len()).collect();
        order.sort_by_key(|&k| (std::cmp::Reverse(kinds[k].m), k));
        let nb = order.len().min(2);
        let mut big = order[..nb].to_vec();
        let mut small = order[nb..].to_vec();
        big.sort_unstable();
        small.sort_unstable();
        Ok(Model { kinds, basics, plans, size, n_defs, qd, norm, big, small })
    }

    pub fn plans(&self) -> &[Plan] {
        &self.plans
    }

    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    pub fn basics(&self) -> &[DefId] {
        &self.basics
    }

    pub fn size(&self) -> &[f64] {
        &self.size
    }

    /// Can a slot draw `d`?
    pub fn in_pools(&self, d: DefId) -> bool {
        self.qd.get(d as usize).is_some_and(|x| x.is_some())
    }

    /// The pool's slot count (the pool's size).
    pub fn pool_size(&self) -> usize {
        self.kinds.iter().map(|k| k.m).sum()
    }
}

/// A corrected definition's class (module docs): its card, its probability per kind, its likelihood (`Like::Mix`
/// or `Like::Exact`).
struct Corr {
    def: DefId,
    q: Vec<(usize, f64)>,
    like: Like,
    r: usize,
}

impl Corr {
    /// The designations: (copies designated, weight) - a mixture's C(D, r + j) designates r + j copies and leaves
    /// the card in the fresh fill (weight c[j] (a t)^(r + j)); an exact W designates all D in-deck copies and keeps
    /// the card out of the fill (weight W(D) (a t)^D). Sizes above `dmax` are left out (no deck holds them).
    fn opts(&self, at: f64, dmax: usize) -> Vec<(usize, f64)> {
        let mut out = Vec::new();
        match &self.like {
            Like::Mix(c) => {
                for (j, &x) in c.iter().enumerate() {
                    let s = self.r + j;
                    let w = x * pow(at, s);
                    if s <= dmax && w > 0.0 {
                        out.push((s, w));
                    }
                }
            }
            Like::Exact(w) => {
                for dd in self.r..w.len().min(dmax + 1) {
                    let x = w[dd] * pow(at, dd);
                    if x > 0.0 {
                        out.push((dd, x));
                    }
                }
            }
            Like::Blind => unreachable!("a blind definition is a plain class"),
        }
        out
    }

    /// Does the fresh fill leave this card out (an exact W)?
    fn excluded(&self) -> bool {
        matches!(self.like, Like::Exact(_))
    }
}

/// The exact classes' weight of an entry: prod_j W_j(D_j) (a_j t_j)^D_j.
fn exact_weight(ex: &[Corr], ats: &[f64], ds: &[u8]) -> f64 {
    let mut f = 1.0;
    for ((cl, &at), &d) in ex.iter().zip(ats).zip(ds) {
        let Like::Exact(w) = &cl.like else { unreachable!() };
        f *= w[d as usize] * pow(at, d as usize);
    }
    f
}

/// W(D) of cards seen blind and then seen again, as a mixture of designations (`Like::Mix`): W(D) = (D)_r Q(D - r)
/// with Q(f) = prod_s (b_s f + e_s) (every b_s, e_s >= 0) - Q's coefficients in powers of f, turned into falling
/// factorials f^k = sum_j S(k, j) (f)_j (Stirling numbers of the second kind, >= 0) and (D)_r (D - r)_j =
/// (D)_(r + j) = (r + j)! C(D, r + j): c[j] = (r + j)! sum_k Q_k S(k, j), all >= 0.
pub fn seen_again_mix(r: usize, factors: &[(f64, f64)]) -> Vec<f64> {
    let mut qp = vec![1.0];
    for &(b, e) in factors {
        assert!(b >= 0.0 && e >= 0.0, "seen_again_mix: a factor b f + e with b, e >= 0");
        let mut next = vec![0.0; qp.len() + 1];
        for (k, &x) in qp.iter().enumerate() {
            next[k] += x * e;
            next[k + 1] += x * b;
        }
        qp = next;
    }
    let g = qp.len() - 1;
    // S(k, j) by the recurrence S(k, j) = j S(k - 1, j) + S(k - 1, j - 1)
    let mut st = vec![vec![0.0; g + 1]; g + 1];
    st[0][0] = 1.0;
    for k in 1..=g {
        for j in 1..=k {
            st[k][j] = j as f64 * st[k - 1][j] + st[k - 1][j - 1];
        }
    }
    let c: Vec<f64> = (0..=g).map(|j| fact(r + j) * (j..=g).map(|k| qp[k] * st[k][j]).sum::<f64>()).collect();
    assert!(c.iter().any(|&x| x > 0.0), "seen_again_mix: a likelihood of no weight");
    c
}

/// The fill's per-plan evaluator: the binomial of each kind's free slots, products by halves, cached.
struct Free<'a> {
    model: &'a Model,
    o: Vec<f64>,
    p: Vec<f64>,
    dmax: usize,
    big: HashMap<(u64, usize), Vec<f64>>,
    small: HashMap<(u64, usize), Vec<f64>>,
    corr: HashMap<(u64, usize, usize), Vec<f64>>,
}

const NO_MARK: usize = usize::MAX;

impl<'a> Free<'a> {
    /// Kind k's e free slots by their in-deck count j: C(e, j) p^j o^(e - j) (times j when marked), to degree dmax.
    fn kind_poly(&self, k: usize, e: usize, mark: bool) -> Vec<f64> {
        (0..=e.min(self.dmax)).map(|j| binom(e, j) * pow(self.p[k], j) * pow(self.o[k], e - j) * if mark { j as f64 } else { 1.0 }).collect()
    }

    fn half(&mut self, kinds: &[usize], u: u64, mark: usize, which: bool) -> Vec<f64> {
        let mut key = 0u64;
        for &k in kinds {
            key = add(key, k, get(u, k));
        }
        let mk = if kinds.contains(&mark) { mark } else { NO_MARK };
        let cache = if which { &self.big } else { &self.small };
        if let Some(v) = cache.get(&(key, mk)) {
            return v.clone();
        }
        let mut poly = vec![1.0];
        for &k in kinds {
            let e = self.model.kinds[k].m - get(u, k);
            poly = mul(&poly, &self.kind_poly(k, e, k == mk), self.dmax);
        }
        let cache = if which { &mut self.big } else { &mut self.small };
        cache.insert((key, mk), poly.clone());
        poly
    }

    /// The fill's weight at occupancy u: sum_j rho[|u| + j] [x^j] prod_k free(k) (kind `mark`'s in-deck count
    /// multiplied in when marked); `rid` names `rho` in the cache.
    fn f(&mut self, u: u64, rho: &[f64], rid: usize, mark: usize) -> f64 {
        let nk = self.model.kinds.len();
        let tu = total(u, nk);
        if tu > self.dmax {
            return 0.0;
        }
        let big_kinds = self.model.big.clone();
        let small_kinds = self.model.small.clone();
        let b = self.half(&big_kinds, u, mark, true);
        let mut skey = 0u64;
        for &k in &small_kinds {
            skey = add(skey, k, get(u, k));
        }
        let smk = if small_kinds.contains(&mark) { mark } else { NO_MARK };
        let corr = match self.corr.get(&(skey, smk, rid)) {
            Some(c) => c.clone(),
            None => {
                let s = self.half(&small_kinds, u, mark, false);
                let c: Vec<f64> = (0..=self.dmax).map(|j| s.iter().enumerate().filter(|(i, _)| j + i <= self.dmax).map(|(i, &x)| x * rho[j + i]).sum()).collect();
                self.corr.insert((skey, smk, rid), c.clone());
                c
            }
        };
        b.iter().enumerate().filter(|(a, _)| a + tu <= self.dmax).map(|(a, &x)| x * corr[a + tu]).sum()
    }
}

/// One plan's share of a request.
struct PlanReq {
    c: usize,
    /// The final occupancies u with A(u) prod (m)_u F(u) (cumulative).
    us: Vec<u64>,
    cum: Vec<f64>,
    /// The table before each mixture class (the first: the plain and exact classes' table with this plan's weights).
    layers: Vec<BTreeMap<u64, f64>>,
    o: Vec<f64>,
    p: Vec<f64>,
    /// rho~(P): rho(P) Basic_c(n - P) / N_c(P).
    rho: Vec<f64>,
    /// Per kind the in-deck and sideboard draws' cards and cumulative weights.
    draw_in: Vec<(Vec<DefId>, Vec<f64>)>,
    draw_out: Vec<(Vec<DefId>, Vec<f64>)>,
    /// Per basic type its generating function f_b(k) = (beta t)^k / k! W_b(k), k = 0..=n.
    basic_f: Vec<Vec<f64>>,
}

/// A request of the model: everything a draw needs, shared by the K draws of one deal request (ENGINE.md 140.4).
pub struct Request<'a> {
    model: &'a Model,
    n: usize,
    dmax: usize,
    /// R's pool part: plain definitions (copies forced in) and corrected classes (the `nx` exact ones first, then the
    /// mixtures).
    plain: Vec<(DefId, usize)>,
    corr: Vec<Corr>,
    nx: usize,
    /// The exact classes' tables, shared by the plans: `ex[j]` before exact class j (`ex[0]`: the plain classes'
    /// A(u)), `ex[nx]` the last, by (occupancy, each exact class's D so far); a plan weighs an entry by
    /// prod_j W_j(D_j) (a_j t_j)^D_j.
    ex: Vec<BTreeMap<(u64, Vec<u8>), f64>>,
    /// R's copies of each basic type.
    basic_r: Vec<usize>,
    tilt: Vec<f64>,
    plans: Vec<PlanReq>,
    plan_cum: Vec<f64>,
    /// Per plan of `plans`: its posterior weight (normalized).
    weights: Vec<f64>,
}

/// A sample: the deck (sorted) and the sideboard (the pool's other cards, sorted), and its plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub deck: Vec<DefId>,
    pub sideboard: Vec<DefId>,
    pub plan: usize,
}

impl Model {
    /// The request of a deck of size `n` given R (`shown`: each definition once, with its copies and weight) and
    /// the tilt per definition (None: 1).
    pub fn request<'a>(&'a self, n: usize, shown: &[RDef], tilt: Option<&dyn Fn(DefId) -> f64>) -> Request<'a> {
        let nk = self.kinds.len();
        let dmax = n.min(self.size.len() - 1);
        let mut t = vec![1.0; self.n_defs];
        if let Some(f) = tilt {
            for (d, x) in t.iter_mut().enumerate() {
                if self.qd[d].is_some() || self.basics.contains(&(d as DefId)) {
                    let w = f(d as DefId);
                    assert!(w.is_finite() && w > 0.0, "the stated sealed prior: a tilt of {w} (finite, > 0)");
                    *x = w;
                }
            }
        }
        let mut plain: Vec<(DefId, usize)> = Vec::new();
        let mut corr: Vec<Corr> = Vec::new();
        let mut basic_w: Vec<Option<&RDef>> = vec![None; self.basics.len()];
        for x in shown {
            if let Some(b) = self.basics.iter().position(|&b| b == x.def) {
                basic_w[b] = Some(x);
                continue;
            }
            let Some(q) = self.qd.get(x.def as usize).and_then(|q| q.as_ref()) else {
                panic!("the stated sealed prior: a seen card ({}) no slot of the collation draws", x.def)
            };
            let q: Vec<(usize, f64)> = q.iter().enumerate().filter(|(_, &p)| p > 0.0).map(|(k, &p)| (k, p)).collect();
            match &x.like {
                Like::Blind => plain.push((x.def, x.r)),
                like => corr.push(Corr { def: x.def, q, like: like.clone(), r: x.r }),
            }
        }
        // The plain classes (identical probability vectors grouped: their split over the kinds is one multinomial;
        // the factor s! / prod R_i! is common to every outcome and dropped).
        let mut classes: BTreeMap<Vec<u64>, usize> = BTreeMap::new();
        for &(d, r) in &plain {
            let q = self.qd[d as usize].as_ref().unwrap();
            *classes.entry(q.iter().map(|x| x.to_bits()).collect()).or_default() += r;
        }
        let mut a: BTreeMap<u64, f64> = BTreeMap::new();
        a.insert(0, 1.0);
        for (bits, &s) in &classes {
            let ks: Vec<(usize, f64)> = bits.iter().enumerate().map(|(k, &b)| (k, f64::from_bits(b))).filter(|x| x.1 > 0.0).collect();
            let mut next: BTreeMap<u64, f64> = BTreeMap::new();
            for (&u, &w) in &a {
                if total(u, nk) + s > dmax {
                    continue;
                }
                splits(&ks, s, &|k| self.kinds[k].m - get(u, k), &mut |v, x| {
                    let mut nu = u;
                    for (i, &(k, _)) in ks.iter().enumerate() {
                        nu = add(nu, k, v[i]);
                    }
                    *next.entry(nu).or_default() += w * x;
                });
            }
            a = next;
        }
        // the exact classes first (stable: R's order within each kind of class), their tables shared by the plans
        corr.sort_by_key(|c| !c.excluded());
        let nx = corr.iter().filter(|c| c.excluded()).count();
        let mut ex: Vec<BTreeMap<(u64, Vec<u8>), f64>> = vec![a.iter().map(|(&u, &w)| ((u, Vec::new()), w)).collect()];
        for cl in &corr[..nx] {
            let Like::Exact(wv) = &cl.like else { unreachable!() };
            let mut next: BTreeMap<(u64, Vec<u8>), f64> = BTreeMap::new();
            for ((u, ds), &w) in ex.last().unwrap() {
                let tu = total(*u, nk);
                for dd in cl.r..wv.len().min(dmax + 1) {
                    if tu + dd > dmax {
                        break;
                    }
                    if !(wv[dd] > 0.0) {
                        continue;
                    }
                    splits(&cl.q, dd, &|k| self.kinds[k].m - get(*u, k), &mut |v, x| {
                        let mut nu = *u;
                        for (i, &(k, _)) in cl.q.iter().enumerate() {
                            nu = add(nu, k, v[i]);
                        }
                        let mut nd = ds.clone();
                        nd.push(dd as u8);
                        *next.entry((nu, nd)).or_default() += w * x;
                    });
                }
            }
            ex.push(next);
        }
        let mut plans = Vec::new();
        for (c, plan) in self.plans.iter().enumerate() {
            if plan.pi <= 0.0 {
                continue;
            }
            let pc: f64 = plain.iter().map(|&(d, r)| pow(plan.a[d as usize] * t[d as usize], r)).product();
            if pc <= 0.0 || a.is_empty() {
                continue;
            }
            // the basics: f_b(k) and Basic_c(B) = B! [y^B] prod_b f_b
            let basic_f: Vec<Vec<f64>> = (0..self.basics.len())
                .map(|b| {
                    let bt = plan.beta[b] * t[self.basics[b] as usize];
                    (0..=n)
                        .map(|k| {
                            let w = match basic_w[b] {
                                None => 1.0,
                                Some(RDef { r, like: Like::Blind, .. }) => binom(k, *r),
                                Some(RDef { r, like: Like::Mix(c), .. }) => c.iter().enumerate().map(|(j, &x)| x * binom(k, r + j)).sum(),
                                Some(RDef { like: Like::Exact(w), .. }) => w.get(k).copied().unwrap_or(0.0),
                            };
                            pow(bt, k) / fact(k) * w
                        })
                        .collect()
                })
                .collect();
            let mut bp = vec![1.0];
            for f in &basic_f {
                bp = mul(&bp, f, n);
            }
            let rho: Vec<f64> = (0..=dmax)
                .map(|p| {
                    let nn = self.norm[c].get(p).copied().unwrap_or(0.0);
                    let bb = bp.get(n - p).copied().unwrap_or(0.0) * fact(n - p);
                    if nn > 0.0 { self.size[p] * bb / nn } else { 0.0 }
                })
                .collect();
            if rho.iter().all(|&x| x <= 0.0) {
                continue;
            }
            // the exact classes' weights W(D) (a t)^D, then the mixtures, plan by plan
            let ats: Vec<f64> = corr[..nx].iter().map(|cl| plan.a[cl.def as usize] * t[cl.def as usize]).collect();
            let mut base: BTreeMap<u64, f64> = BTreeMap::new();
            for ((u, ds), &w) in &ex[nx] {
                let f = exact_weight(&corr[..nx], &ats, ds);
                if f > 0.0 {
                    *base.entry(*u).or_default() += w * f;
                }
            }
            let mut layers = vec![base.clone()];
            let mut cur = base;
            for cl in &corr[nx..] {
                let at = plan.a[cl.def as usize] * t[cl.def as usize];
                let mut next: BTreeMap<u64, f64> = BTreeMap::new();
                let opts = cl.opts(at, dmax);
                for (&u, &w) in &cur {
                    let tu = total(u, nk);
                    for &(dd, wd) in &opts {
                        if tu + dd > dmax {
                            continue;
                        }
                        splits(&cl.q, dd, &|k| self.kinds[k].m - get(u, k), &mut |v, x| {
                            let mut nu = u;
                            for (i, &(k, _)) in cl.q.iter().enumerate() {
                                nu = add(nu, k, v[i]);
                            }
                            *next.entry(nu).or_default() += w * wd * x;
                        });
                    }
                }
                cur = next;
                layers.push(cur.clone());
            }
            layers.pop();
            let (o, p) = self.free_rates(plan, &t, &corr);
            let mut fr = Free { model: self, o: o.clone(), p: p.clone(), dmax, big: HashMap::new(), small: HashMap::new(), corr: HashMap::new() };
            let mut us = Vec::new();
            let mut cum = Vec::new();
            let mut z = 0.0;
            for (&u, &w) in &cur {
                let ff: f64 = (0..nk).map(|k| (0..get(u, k)).fold(1.0, |x, i| x * (self.kinds[k].m - i) as f64)).product();
                let v = w * ff * fr.f(u, &rho, 0, NO_MARK);
                if v > 0.0 {
                    z += v;
                    us.push(u);
                    cum.push(z);
                }
            }
            if z <= 0.0 {
                continue;
            }
            let weight = plan.pi * pc * z;
            let draws = |inside: bool| -> Vec<(Vec<DefId>, Vec<f64>)> {
                self.kinds
                    .iter()
                    .map(|kind| {
                        let mut ds = Vec::new();
                        let mut cw = Vec::new();
                        let mut s = 0.0;
                        for &(d, q) in &kind.q {
                            let x = if inside {
                                if corr.iter().any(|c| c.def == d && c.excluded()) { 0.0 } else { q * plan.a[d as usize] * t[d as usize] }
                            } else {
                                q * (1.0 - plan.a[d as usize])
                            };
                            if x > 0.0 {
                                s += x;
                                ds.push(d);
                                cw.push(s);
                            }
                        }
                        (ds, cw)
                    })
                    .collect()
            };
            plans.push((weight, PlanReq { c, us, cum, layers, o, p, rho, draw_in: draws(true), draw_out: draws(false), basic_f }));
        }
        let zt: f64 = plans.iter().map(|x| x.0).sum();
        assert!(
            zt > 0.0 && zt.is_finite(),
            "the stated sealed prior: no plan holds the seen cards (n {n}, {} seen definitions) - the model's support must cover every real deck",
            shown.len()
        );
        let weights: Vec<f64> = plans.iter().map(|x| x.0 / zt).collect();
        let mut plan_cum = Vec::new();
        let mut s = 0.0;
        for x in &plans {
            s += x.0;
            plan_cum.push(s);
        }
        let basic_r = basic_w.iter().map(|x| x.map_or(0, |x| x.r)).collect();
        Request { model: self, n, dmax, plain, corr, nx, ex, basic_r, tilt: t, plans: plans.into_iter().map(|x| x.1).collect(), plan_cum, weights }
    }

    /// A plan's free slot rates per kind: out o_k = sum q (1 - a), in p_k = sum q a t over the cards the fill holds
    /// (all but the exact corrected ones).
    fn free_rates(&self, plan: &Plan, t: &[f64], corr: &[Corr]) -> (Vec<f64>, Vec<f64>) {
        let o = self.kinds.iter().map(|k| k.q.iter().map(|&(d, q)| q * (1.0 - plan.a[d as usize])).sum()).collect();
        let p = self
            .kinds
            .iter()
            .map(|k| k.q.iter().filter(|(d, _)| !corr.iter().any(|c| c.def == *d && c.excluded())).map(|&(d, q)| q * plan.a[d as usize] * t[d as usize]).sum())
            .collect();
        (o, p)
    }
}

impl<'a> Request<'a> {
    /// The posterior plan weights: (plan index of the model, weight).
    pub fn plan_weights(&self) -> Vec<(usize, f64)> {
        self.plans.iter().zip(&self.weights).map(|(p, &w)| (p.c, w)).collect()
    }

    /// One exact draw of (plan, pool, deck).
    pub fn draw(&self, rng: &mut Rng) -> Sample {
        let m = self.model;
        let nk = m.kinds.len();
        let pr = &self.plans[pick_cum(rng, &self.plan_cum)];
        let plan = &m.plans[pr.c];
        let u_full = pr.us[pick_cum(rng, &pr.cum)];
        let mut deck: Vec<DefId> = Vec::with_capacity(self.n);
        let mut side: Vec<DefId> = Vec::new();
        for &(d, r) in &self.plain {
            deck.extend(std::iter::repeat_n(d, r));
        }
        // the mixture classes, backwards: each one's designated copies and their split
        let mut u = u_full;
        let nx = self.nx;
        for (j, cl) in self.corr.iter().enumerate().skip(nx).rev() {
            let layer = &pr.layers[j - nx];
            let at = plan.a[cl.def as usize] * self.tilt[cl.def as usize];
            let mut opts: Vec<(u64, usize)> = Vec::new();
            let mut ws: Vec<f64> = Vec::new();
            for (dd, wd) in cl.opts(at, self.dmax) {
                splits(&cl.q, dd, &|k| get(u, k), &mut |v, x| {
                    let mut prev = u;
                    for (i, &(k, _)) in cl.q.iter().enumerate() {
                        prev -= (v[i] as u64) << (BITS * k as u32);
                    }
                    if let Some(&w) = layer.get(&prev) {
                        opts.push((prev, dd));
                        ws.push(w * wd * x);
                    }
                });
            }
            let i = pick(rng, &ws, "a corrected card's copies");
            u = opts[i].0;
            deck.extend(std::iter::repeat_n(cl.def, opts[i].1));
        }
        // the exact classes: their D's given the occupancy, then each one's split, backwards
        if nx > 0 {
            let ats: Vec<f64> = self.corr[..nx].iter().map(|cl| plan.a[cl.def as usize] * self.tilt[cl.def as usize]).collect();
            let mut cand: Vec<&Vec<u8>> = Vec::new();
            let mut ws: Vec<f64> = Vec::new();
            for ((uu, ds), &w) in self.ex[nx].range((u, Vec::new())..) {
                if *uu != u {
                    break;
                }
                cand.push(ds);
                ws.push(w * exact_weight(&self.corr[..nx], &ats, ds));
            }
            let ds = cand[pick(rng, &ws, "the exact classes' copies")].clone();
            for j in (0..nx).rev() {
                let cl = &self.corr[j];
                let dd = ds[j] as usize;
                let before = ds[..j].to_vec();
                let mut opts: Vec<u64> = Vec::new();
                let mut ws: Vec<f64> = Vec::new();
                splits(&cl.q, dd, &|k| get(u, k), &mut |v, x| {
                    let mut prev = u;
                    for (i, &(k, _)) in cl.q.iter().enumerate() {
                        prev -= (v[i] as u64) << (BITS * k as u32);
                    }
                    if let Some(&w) = self.ex[j].get(&(prev, before.clone())) {
                        opts.push(prev);
                        ws.push(w * x);
                    }
                });
                u = opts[pick(rng, &ws, "an exact class's split")];
                deck.extend(std::iter::repeat_n(cl.def, dd));
            }
        }
        // the free slots: the deck's size P, then each kind's in-deck count
        let tu = total(u_full, nk);
        let e: Vec<usize> = (0..nk).map(|k| m.kinds[k].m - get(u_full, k)).collect();
        let fr = Free { model: m, o: pr.o.clone(), p: pr.p.clone(), dmax: self.dmax, big: HashMap::new(), small: HashMap::new(), corr: HashMap::new() };
        let polys: Vec<Vec<f64>> = (0..nk).map(|k| fr.kind_poly(k, e[k], false)).collect();
        let mut suffix = vec![vec![1.0]; nk + 1];
        for k in (0..nk).rev() {
            suffix[k] = mul(&polys[k], &suffix[k + 1], self.dmax);
        }
        let w: Vec<f64> = (0..=self.dmax - tu).map(|j| suffix[0].get(j).copied().unwrap_or(0.0) * pr.rho[tu + j]).collect();
        let mut left = pick(rng, &w, "the deck's size");
        let size = tu + left;
        for k in 0..nk {
            let w: Vec<f64> = (0..=left).map(|j| polys[k].get(j).copied().unwrap_or(0.0) * suffix[k + 1].get(left - j).copied().unwrap_or(0.0)).collect();
            let j = pick(rng, &w, "a kind's in-deck count");
            left -= j;
            let (ds, cw) = &pr.draw_in[k];
            for _ in 0..j {
                deck.push(ds[pick_cum(rng, cw)]);
            }
            let (ds, cw) = &pr.draw_out[k];
            for _ in 0..e[k] - j {
                side.push(ds[pick_cum(rng, cw)]);
            }
        }
        // the basics: B = n - P, each type's count from its exact law
        let b = self.n - size;
        let nb = m.basics.len();
        let mut prefix = vec![vec![1.0]; nb + 1];
        for i in 0..nb {
            prefix[i + 1] = mul(&prefix[i], &pr.basic_f[i], b);
        }
        let mut left = b;
        for i in (0..nb).rev() {
            let w: Vec<f64> = (0..=left).map(|k| pr.basic_f[i][k] * prefix[i].get(left - k).copied().unwrap_or(0.0)).collect();
            let k = pick(rng, &w, "a basic land's count");
            deck.extend(std::iter::repeat_n(m.basics[i], k));
            left -= k;
        }
        deck.sort_unstable();
        side.sort_unstable();
        assert_eq!(deck.len(), self.n, "the stated sealed prior: a deck of {} cards", deck.len());
        Sample { deck, sideboard: side, plan: pr.c }
    }

    /// The exact expected copies of each card definition in the deck beyond R (indexed by `DefId`): the posterior's
    /// marginals (with this request's tilt).
    pub fn expected_fill(&self) -> Vec<f64> {
        let m = self.model;
        let nk = m.kinds.len();
        let mut e = vec![0.0; m.n_defs];
        for (pr, &wc) in self.plans.iter().zip(&self.weights) {
            let plan = &m.plans[pr.c];
            let mut fr = Free { model: m, o: pr.o.clone(), p: pr.p.clone(), dmax: self.dmax, big: HashMap::new(), small: HashMap::new(), corr: HashMap::new() };
            // the corrected classes' moments: the final table with sum D_j per class (the exact ones from their
            // shared table, the mixtures layer by layer)
            let nx = self.nx;
            let ats: Vec<f64> = self.corr[..nx].iter().map(|cl| plan.a[cl.def as usize] * self.tilt[cl.def as usize]).collect();
            let mut cur: BTreeMap<u64, Vec<f64>> = BTreeMap::new();
            for ((u, ds), &w) in &self.ex[nx] {
                let f = exact_weight(&self.corr[..nx], &ats, ds);
                if f > 0.0 {
                    let ent = cur.entry(*u).or_insert_with(|| vec![0.0; 1 + self.corr.len()]);
                    ent[0] += w * f;
                    for (j, &d) in ds.iter().enumerate() {
                        ent[1 + j] += w * f * d as f64;
                    }
                }
            }
            for (j, cl) in self.corr.iter().enumerate().skip(nx) {
                let at = plan.a[cl.def as usize] * self.tilt[cl.def as usize];
                let mut next: BTreeMap<u64, Vec<f64>> = BTreeMap::new();
                let opts = cl.opts(at, self.dmax);
                for (&u, w) in &cur {
                    let tu = total(u, nk);
                    for &(dd, wd) in &opts {
                        if tu + dd > self.dmax {
                            continue;
                        }
                        splits(&cl.q, dd, &|k| m.kinds[k].m - get(u, k), &mut |v, x| {
                            let mut nu = u;
                            for (i, &(k, _)) in cl.q.iter().enumerate() {
                                nu = add(nu, k, v[i]);
                            }
                            let ent = next.entry(nu).or_insert_with(|| vec![0.0; 1 + self.corr.len()]);
                            for (i, y) in w.iter().enumerate() {
                                ent[i] += y * wd * x;
                            }
                            ent[1 + j] += w[0] * wd * x * dd as f64;
                        });
                    }
                }
                cur = next;
            }
            // rho~ with each basic type's count marked
            let nb = m.basics.len();
            let mut rhos = vec![pr.rho.clone()];
            for b in 0..nb {
                let mut bp = vec![1.0];
                for (i, f) in pr.basic_f.iter().enumerate() {
                    let g: Vec<f64> = if i == b { f.iter().enumerate().map(|(k, &x)| x * k as f64).collect() } else { f.clone() };
                    bp = mul(&bp, &g, self.n);
                }
                let mut full = vec![1.0];
                for f in &pr.basic_f {
                    full = mul(&full, f, self.n);
                }
                // rho~_b(P) = rho~(P) E[B_b | B] (rho~ already holds Basic_c(B))
                rhos.push((0..=self.dmax).map(|p| if pr.rho[p] > 0.0 { pr.rho[p] * bp[self.n - p] / full[self.n - p] } else { 0.0 }).collect());
            }
            let ff = |u: u64| -> f64 { (0..nk).map(|k| (0..get(u, k)).fold(1.0, |x, i| x * (m.kinds[k].m - i) as f64)).product() };
            let mut z = 0.0;
            let mut ek = vec![0.0; nk];
            let mut ed = vec![0.0; self.corr.len()];
            let mut eb = vec![0.0; nb];
            for (&u, w) in &cur {
                let base = ff(u);
                let f0 = fr.f(u, &rhos[0], 0, NO_MARK);
                z += w[0] * base * f0;
                for j in 0..self.corr.len() {
                    ed[j] += w[1 + j] * base * f0;
                }
                for (k, x) in ek.iter_mut().enumerate() {
                    *x += w[0] * base * fr.f(u, &rhos[0], 0, k);
                }
                for (b, x) in eb.iter_mut().enumerate() {
                    *x += w[0] * base * fr.f(u, &rhos[1 + b], 1 + b, NO_MARK);
                }
            }
            assert!(z > 0.0, "the stated sealed prior: a plan of no weight in its own request");
            for k in 0..nk {
                let (ds, cw) = &pr.draw_in[k];
                let tot = cw.last().copied().unwrap_or(0.0);
                if tot <= 0.0 {
                    continue;
                }
                let mut prev = 0.0;
                for (i, &d) in ds.iter().enumerate() {
                    e[d as usize] += wc * ek[k] / z * (cw[i] - prev) / tot;
                    prev = cw[i];
                }
            }
            for (j, cl) in self.corr.iter().enumerate() {
                e[cl.def as usize] += wc * (ed[j] / z - cl.r as f64);
            }
            for b in 0..nb {
                e[m.basics[b] as usize] += wc * (eb[b] / z - self.basic_r[b] as f64);
            }
        }
        e
    }
}

// ---- The EoE model: the collation's slot kinds and the fitted plans (ENGINE.md 277) ----

/// The fitted parameters (`mtgz/sealed/deck_prior_fit.py` on our own self-play decks; ENGINE.md 277.3).
pub const EOE_DECK_PRIOR: &str = include_str!("../../../../data/sealed/eoe_deck_prior.json");

const COLOUR_CHARS: [char; 5] = ['W', 'U', 'B', 'R', 'G'];

fn mask(s: &str) -> u8 {
    s.chars().fold(0u8, |m, c| m | COLOUR_CHARS.iter().position(|&x| x == c).map_or_else(|| panic!("a colour {c:?}"), |i| 1 << i))
}

/// A card's role under a plan (main colours, splash colour; ENGINE.md 277.2): a nonland card of colours K is `on`
/// when K is within the main colours (colourless included), `splash` when the splash is in K and K within main +
/// splash, else `off`; a land of colour identity I is `on` when I is empty or meets main + splash, else `off`. The
/// fitting tool's `role` is the same rule.
pub fn role(colors: &str, identity: &str, land: bool, main: u8, splash: u8) -> &'static str {
    if land {
        let i = mask(identity);
        return if i == 0 || i & (main | splash) != 0 { "on" } else { "off" };
    }
    let k = mask(colors);
    if k & !main == 0 {
        "on"
    } else if splash != 0 && k & splash != 0 && k & !(main | splash) == 0 {
        "splash"
    } else {
        "off"
    }
}

/// The EoE model of `collation` with `boosters` boosters (built once per pair).
pub fn eoe(collation: super::collation::Collation, boosters: usize) -> std::sync::Arc<Model> {
    use std::sync::{Arc, Mutex, OnceLock};
    static MODELS: OnceLock<Mutex<Vec<((super::collation::Collation, usize), Arc<Model>)>>> = OnceLock::new();
    let mut v = MODELS.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, m)) = v.iter().find(|x| x.0 == (collation, boosters)) {
        return m.clone();
    }
    let m = Arc::new(eoe_model(collation, boosters).unwrap_or_else(|e| panic!("the stated sealed prior's EoE model: {e}")));
    v.push(((collation, boosters), m.clone()));
    m
}

fn eoe_model(collation: super::collation::Collation, boosters: usize) -> Result<Model, String> {
    use super::collation::{set_data, Generator};
    let db = super::db();
    let gen = Generator::get(collation, false);
    let mut kinds = Vec::new();
    for (m, names) in gen.slot_kinds(boosters) {
        let mut q: BTreeMap<DefId, f64> = BTreeMap::new();
        for (name, p) in names {
            let d = super::card_id(db, name)?;
            *q.entry(d).or_default() += p;
        }
        kinds.push(Kind { m, q: q.into_iter().collect() });
    }
    let basics: Vec<DefId> = crate::az::pools::basic_ids(db).to_vec();
    let basic_colour: Vec<u8> = basics
        .iter()
        .map(|&b| match db.def(b).name.as_str() {
            "Plains" => 1,
            "Island" => 2,
            "Swamp" => 4,
            "Mountain" => 8,
            "Forest" => 16,
            n => panic!("a basic land {n}"),
        })
        .collect();
    let v: serde_json::Value = serde_json::from_str(EOE_DECK_PRIOR).map_err(|e| format!("eoe_deck_prior.json: {e}"))?;
    if v["format"] != "mtgz-eoe-deck-prior" || v["version"] != 1 {
        return Err("eoe_deck_prior.json: not an mtgz-eoe-deck-prior version 1 file".into());
    }
    let cards = v["cards"].as_object().ok_or("eoe_deck_prior.json: cards")?;
    let set = set_data();
    let num = |x: &serde_json::Value, what: &str| x.as_f64().ok_or_else(|| format!("eoe_deck_prior.json: {what} is not a number"));
    let mut plan_rows: Vec<(String, f64, u8, u8, Vec<f64>)> = Vec::new();
    for p in v["plans"].as_array().ok_or("eoe_deck_prior.json: plans")? {
        let main = p["main"].as_str().ok_or("plan main")?;
        let splash = p["splash"].as_str().ok_or("plan splash")?;
        let beta: Vec<f64> = basic_colour.iter().map(|&c| num(&p["basics"][COLOUR_CHARS[c.trailing_zeros() as usize].to_string()], "a plan's basic share")).collect::<Result<_, _>>()?;
        let name = if splash.is_empty() { main.to_string() } else { format!("{main}+{splash}") };
        plan_rows.push((name, num(&p["pi"], "pi")?, mask(main), mask(splash), beta));
    }
    let any_beta: Vec<f64> = basic_colour.iter().map(|&c| num(&v["any"]["basics"][COLOUR_CHARS[c.trailing_zeros() as usize].to_string()], "any's basic share")).collect::<Result<_, _>>()?;
    plan_rows.push(("any".into(), num(&v["any"]["pi"], "any pi")?, 0, 0, any_beta));
    let mut plans = Vec::new();
    for (name, pi, main, splash, beta) in plan_rows {
        let mut a = vec![0.0; db.len()];
        for c in &set.cards {
            if c.sheet == "basic" || EXCLUDED_NAMES.contains(&c.name) {
                continue;
            }
            let d = super::card_id(db, c.name)?;
            let r = if name == "any" { "any" } else { role(c.colors, c.color_identity, c.land, main, splash) };
            let x = cards.get(c.name).ok_or_else(|| format!("eoe_deck_prior.json: no rates for {}", c.name))?;
            a[d as usize] = num(&x[r], &format!("{}'s {r} rate", c.name))?;
        }
        plans.push(Plan { name, pi, a, beta });
    }
    let size: Vec<f64> = v["size"].as_array().ok_or("eoe_deck_prior.json: size")?.iter().map(|x| num(x, "a size share")).collect::<Result<_, _>>()?;
    for k in &kinds {
        for &(d, _) in &k.q {
            if plans.iter().all(|p| p.a[d as usize] == 0.0) {
                return Err(format!("{}: a pool card no plan ever plays", db.def(d).name));
            }
        }
    }
    Model::new(kinds, basics, plans, size, db.len())
}

const EXCLUDED_NAMES: &[&str] = super::collation::EXCLUDED;
