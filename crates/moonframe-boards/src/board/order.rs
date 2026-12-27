//! Where an item stands among the others: a text that sorts, with room for
//! another between any two. The first digits count, so that one put last is
//! no longer than the one before; the rest are a fraction.

/// Digits of the count, sixteen to one.
const COUNT: usize = 10;
/// The first item's: as many go before it as after.
const MIDDLE: u64 = 1 << 39;

fn count(order: &str) -> u64 {
    order
        .get(..COUNT)
        .and_then(|digits| u64::from_str_radix(digits, 16).ok())
        .unwrap_or(MIDDLE)
}

fn whole(count: u64) -> String {
    format!("{count:0COUNT$x}")
}

pub(crate) fn first(before: Option<&str>) -> String {
    whole(before.map_or(MIDDLE, |order| count(order).saturating_sub(1)))
}

pub(crate) fn last(after: Option<&str>) -> String {
    whole(after.map_or(MIDDLE, |order| count(order) + 1))
}

/// One after `low` and before `high`, which is more than it.
pub(crate) fn between(low: &str, high: &str) -> String {
    let (from, to) = (count(low), count(high));
    if to > from + 1 {
        return whole(u64::midpoint(from, to));
    }
    let digits = |order: &str| -> Vec<u32> {
        order
            .chars()
            .skip(COUNT)
            .filter_map(|digit| digit.to_digit(16))
            .collect()
    };
    let low = digits(low);
    let mut high = (from == to).then(|| digits(high));
    let mut order = whole(from);
    // Past both there is always room; the bound only keeps a wrong pair from
    // looping.
    for at in 0..=low.len().max(high.as_ref().map_or(0, Vec::len)) + 1 {
        let floor = low.get(at).copied().unwrap_or_default();
        let top = high
            .as_ref()
            .map_or(16, |high| high.get(at).copied().unwrap_or_default());
        let digit = if top > floor + 1 {
            u32::midpoint(floor, top)
        } else {
            floor
        };
        order.extend(char::from_digit(digit, 16));
        if digit > floor {
            break;
        }
        if top > floor {
            high = None;
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_always_room_between_two() {
        let (low, high) = (last(None), last(Some(&last(None))));
        for down in [true, false] {
            let (mut from, mut to) = (low.clone(), high.clone());
            for _ in 0..200 {
                let middle = between(&from, &to);
                assert!(from < middle && middle < to, "{from} {middle} {to}");
                if down {
                    to = middle;
                } else {
                    from = middle;
                }
            }
        }
    }

    #[test]
    fn ends_stay_short() {
        let (mut low, mut high) = (last(None), last(None));
        for _ in 0..5_000 {
            let (before, after) = (first(Some(&low)), last(Some(&high)));
            assert!(before < low && after > high);
            (low, high) = (before, after);
        }
        assert_eq!((low.len(), high.len()), (COUNT, COUNT));
    }
}
