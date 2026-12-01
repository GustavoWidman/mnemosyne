use super::{Block, MemoryId, Span};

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
        .map(|(lo, size)| Span::new(lo, size))
        .collect()
}

/// Tiles `[0, t)` with aligned power-of-two runs, in order, keeping a run whole when it lies
/// inside `[0, t)` and its size is at most `alpha` times its age `t - lo`.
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

/// The block sizes that fit in `t` memories: 2, 4, 8, ... up to `t`.
pub(super) fn sizes(t: u64) -> impl Iterator<Item = u64> {
    std::iter::successors(Some(2u64), |size| size.checked_mul(2)).take_while(move |&size| size <= t)
}

/// The blocks within the first `t` memories that have no summary yet, smallest first, then
/// oldest first.
///
/// Each size's summaries form a dense prefix, so `level_len(size)`, how many summaries of that
/// size exist, says exactly which blocks are missing.
pub fn pending(t: u64, level_len: impl Fn(u64) -> u64) -> impl Iterator<Item = Block> {
    sizes(t).flat_map(move |size| {
        (level_len(size)..t / size)
            .map(move |index| Block::new(index * size, size).expect("an aligned block"))
    })
}

/// How many blocks [`pending`] yields, without listing them.
pub fn pending_count(t: u64, level_len: impl Fn(u64) -> u64) -> u64 {
    sizes(t)
        .map(|size| (t / size).saturating_sub(level_len(size)))
        .sum()
}
