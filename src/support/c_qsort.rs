//! Sorting in the order of the platform's C `qsort()`
//! ([ADR 0007](../../docs/adr/0007-libc-qsort-order.md)).

use std::cell::Cell;
use std::ffi::{c_int, c_void};

unsafe extern "C" {
    fn qsort(
        base: *mut c_void,
        count: usize,
        size: usize,
        compare: unsafe extern "C" fn(*const c_void, *const c_void) -> c_int,
    );
}

thread_local! {
    /// The comparator of the `c_qsort` call running on this thread.
    static COMPARE: Cell<Option<*const dyn Fn(usize, usize) -> i32>> = const { Cell::new(None) };
}

/// Calls the comparator of the running sort on the indices that the two
/// proxy records hold.
unsafe extern "C" fn compare_proxies(a: *const c_void, b: *const c_void) -> c_int {
    // SAFETY: qsort passes pointers to proxy records, which start with an
    // index; the comparator is set for the duration of the sort.
    let (i, j) = unsafe {
        (
            a.cast::<u32>().read_unaligned() as usize,
            b.cast::<u32>().read_unaligned() as usize,
        )
    };
    let compare = COMPARE.with(Cell::get).expect("called from c_qsort");
    // A panic must not unwind into C.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: c_qsort keeps the comparator alive while qsort runs.
        unsafe { (*compare)(i, j) }
    })) {
        Ok(order) => order,
        Err(_) => std::process::abort(),
    }
}

/// Sorts `items` into the order C's `qsort()` gives an array of the same
/// length, with elements of `c_size` bytes, under `compare`, the port of
/// C's comparator: negative, zero or positive like C's.
///
/// Under Miri, which cannot call C, this is a stable sort.
pub(crate) fn c_qsort<T>(items: &mut [T], c_size: usize, compare: impl Fn(&T, &T) -> i32) {
    assert!(c_size >= size_of::<u32>(), "C elements hold an index");
    let count = items.len();
    if cfg!(miri) {
        items.sort_by(|a, b| compare(a, b).cmp(&0));
        return;
    }
    let mut proxies = vec![0_u8; count * c_size];
    for (index, record) in proxies.chunks_exact_mut(c_size).enumerate() {
        record[..4].copy_from_slice(&(index as u32).to_ne_bytes());
    }
    let order = {
        let items: &[T] = items;
        let by_index = |i: usize, j: usize| compare(&items[i], &items[j]);
        let by_index: &dyn Fn(usize, usize) -> i32 = &by_index;
        // SAFETY: only the lifetime changes; `by_index` lives until qsort
        // returns, and the pointer is cleared then.
        let erased = unsafe {
            std::mem::transmute::<
                *const (dyn Fn(usize, usize) -> i32 + '_),
                *const (dyn Fn(usize, usize) -> i32 + 'static),
            >(by_index)
        };
        // A comparator that sorts too gets its own, and puts the outer one back.
        let outer = COMPARE.replace(Some(erased));
        // SAFETY: the buffer holds `count` records of `c_size` bytes.
        unsafe { qsort(proxies.as_mut_ptr().cast(), count, c_size, compare_proxies) };
        COMPARE.set(outer);
        proxies
            .chunks_exact(c_size)
            .map(|record| u32::from_ne_bytes(record[..4].try_into().expect("4 bytes")) as usize)
            .collect::<Vec<_>>()
    };
    apply_order(items, &order);
}

/// Rearranges `items` so that position `k` holds the element that was at
/// `order[k]`.
fn apply_order<T>(items: &mut [T], order: &[usize]) {
    // Follow each cycle of the permutation, swapping into place.
    let mut placed = vec![false; items.len()];
    for start in 0..items.len() {
        if placed[start] {
            continue;
        }
        let mut k = start;
        loop {
            placed[k] = true;
            let source = order[k];
            if source == start {
                break;
            }
            items.swap(k, source);
            k = source;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_order_moves_each_element_to_its_place() {
        let mut items = ['a', 'b', 'c', 'd', 'e'];
        apply_order(&mut items, &[3, 0, 4, 1, 2]);
        assert_eq!(items, ['d', 'a', 'e', 'b', 'c']);
    }

    #[test]
    fn sorts_by_the_comparator() {
        let mut items = vec![5, 3, 9, 1, 3, 7];
        c_qsort(&mut items, 8, |a, b| a - b);
        assert_eq!(items, [1, 3, 3, 5, 7, 9]);
    }

    /// A comparator that sorts too leaves the outer sort its comparator.
    #[test]
    fn a_sort_inside_a_comparator_keeps_the_outer_one() {
        let mut items = vec![vec![4, 3], vec![2, 9], vec![5, 1]];
        c_qsort(&mut items, 8, |a, b| {
            let (mut a, mut b) = (a.clone(), b.clone());
            c_qsort(&mut a, 4, |x, y| x - y);
            c_qsort(&mut b, 4, |x, y| x - y);
            a[0] - b[0]
        });
        assert_eq!(items, [vec![5, 1], vec![2, 9], vec![4, 3]]);
    }
}
