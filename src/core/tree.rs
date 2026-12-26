use super::{MemoryId, Span};

/// The spans the wake document prints for the first `t` memories, oldest first.
///
/// At most `budget` spans tile `[0, t)`. Detail fades with age: recent memories print whole,
/// old ones fold into ever larger blocks. With `t <= budget` every memory prints whole.
///
/// The coarseness is found by bisecting a float threshold `alpha` (a block stays whole when its
/// size is at most `alpha` times its age), then the lines left under the budget go to splitting
/// the newest blocks. The arithmetic is IEEE f64 throughout, so the result matches OptMem's
/// `cover` exactly for every `t` below 2^53.
pub fn cover(t: u64, budget: usize) -> Vec<Span> {
    if t == 0 {
        return Vec::new();
    }
    if t <= budget as u64 {
        return (0..t).map(|id| Span::Memory(MemoryId(id))).collect();
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        let mut count = 0;
        tile(t, mid, |_, _| count += 1);
        if count > budget {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let mut out = Vec::new();
    tile(t, hi, |lo, size| out.push((lo, size)));
    while out.len() < budget {
        let Some(i) = out.iter().rposition(|&(_, size)| size > 1) else {
            break;
        };
        let (lo, size) = out[i];
        let half = size / 2;
        out[i] = (lo, half);
        out.insert(i + 1, (lo + half, half));
    }
    out.into_iter()
        .map(|(lo, size)| Span::new(lo, size).expect("tiles are aligned powers of two"))
        .collect()
}

fn tile(t: u64, alpha: f64, mut emit: impl FnMut(u64, u64)) {
    let mut stack = vec![(0, t.next_power_of_two())];
    while let Some((lo, size)) = stack.pop() {
        if lo >= t {
            continue;
        }
        if size > 1 && (lo + size > t || size as f64 > alpha * (t - lo) as f64) {
            let half = size / 2;
            stack.push((lo + half, half));
            stack.push((lo, half));
        } else {
            emit(lo, size);
        }
    }
}

/// The sizes of the blocks the first `t` memories fill: 2, 4, 8 and up to `t`.
pub fn sizes(t: u64) -> impl Iterator<Item = u64> {
    std::iter::successors(Some(2u64), |size| size.checked_mul(2)).take_while(move |&size| size <= t)
}

/// The aligned spans that tile `[lo, end)`, split evenly down to at most `budget` of them.
///
/// It starts from the fewest spans that tile the range and halves every one of the largest size
/// while the result still fits, so a block opens into pieces of one size.
pub fn split(lo: u64, end: u64, budget: usize) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut at = lo;
    while at < end {
        let aligned = if at == 0 {
            u64::MAX
        } else {
            1 << at.trailing_zeros()
        };
        let size = aligned.min(1 << (end - at).ilog2());
        spans.push((at, size));
        at += size;
    }
    loop {
        let largest = spans.iter().map(|&(_, size)| size).max().unwrap_or(1);
        let halved = spans.iter().filter(|&&(_, size)| size == largest).count();
        if largest == 1 || spans.len() + halved > budget.max(2) {
            break;
        }
        spans = spans
            .into_iter()
            .flat_map(|(lo, size)| {
                let half = size / 2;
                let halves = [(lo, half), (lo + half, half)];
                let whole = [(lo, size)];
                let split = size == largest;
                halves
                    .into_iter()
                    .filter(move |_| split)
                    .chain(whole.into_iter().filter(move |_| !split))
            })
            .collect();
    }
    spans
        .into_iter()
        .map(|(lo, size)| Span::new(lo, size).expect("tiles are aligned powers of two"))
        .collect()
}
