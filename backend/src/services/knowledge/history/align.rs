use super::Change;
use crate::{
    knowledge::{Document, Line},
    materials::Origin,
};
use std::collections::{HashMap, VecDeque};

fn identity(line: &Line, numbered: bool) -> (&str, &str) {
    (if numbered { "" } else { &line.who }, &line.body)
}

// Local paragraphs and data records have positional IDs. Match equal content
// by occurrence and retain an increasing subsequence, avoiding an N x M table.
pub(super) fn paragraphs(old: &Document, new: &Document) -> Vec<Change> {
    let numbered = matches!(old.origin, Some(Origin::Csv | Origin::Json));
    let mut positions = HashMap::<_, VecDeque<usize>>::new();
    for (i, line) in old.lines.iter().enumerate() {
        positions
            .entry(identity(line, numbered))
            .or_default()
            .push_back(i);
    }
    let mut links = Vec::new();
    let mut tails: Vec<(usize, usize)> = Vec::new();
    for (i, line) in new.lines.iter().enumerate() {
        let Some(j) = positions
            .get_mut(&identity(line, numbered))
            .and_then(VecDeque::pop_front)
        else {
            continue;
        };
        let slot = tails.partition_point(|(pos, _)| *pos < j);
        let prev = slot.checked_sub(1).map(|k| tails[k].1);
        let next = (j, links.len());
        links.push((j, i, prev));
        if slot == tails.len() {
            tails.push(next);
        } else {
            tails[slot] = next;
        }
    }
    let mut matched = vec![(old.lines.len(), new.lines.len())];
    let mut cursor = tails.last().map(|t| t.1);
    while let Some(k) = cursor {
        let (j, i, prev) = links[k];
        matched.push((j, i));
        cursor = prev;
    }
    let mut rows = Vec::new();
    let (mut a, mut b) = (0, 0);
    for (j, i) in matched.into_iter().rev() {
        let paired = (j - a).min(i - b);
        rows.extend((0..paired).map(|n| Change::Edited(a + n, b + n)));
        rows.extend((a + paired..j).map(Change::Removed));
        rows.extend((b + paired..i).map(Change::Added));
        if i < new.lines.len() {
            rows.push(Change::Same(i));
        }
        (a, b) = (j + 1, i + 1);
    }
    rows
}
