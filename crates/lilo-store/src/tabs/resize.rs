use super::{Id, Layout, Tabs};

impl Layout {
    // In-order traversal visits one cut between each pair of consecutive leaves.
    fn cut(&mut self, skip: &mut usize) -> Option<&mut f64> {
        let Self::Split {
            first,
            second,
            ratio,
            ..
        } = self
        else {
            return None;
        };
        if let Some(found) = first.cut(skip) {
            return Some(found);
        }
        if *skip == 0 {
            return Some(ratio);
        }
        *skip -= 1;
        second.cut(skip)
    }
}

impl Tabs {
    /// A delayed gesture must still address the same boundary in the visible group.
    pub fn resize_split(&mut self, active: Id, boundary: [Id; 2], ratio: f64) -> bool {
        let Some((folder, _, panes)) = self.split_of(active) else {
            return false;
        };
        if !(0.1..=0.9).contains(&ratio) || self.locked(active) {
            return false;
        }
        let Some(mut skip) = panes.windows(2).position(|pair| pair == boundary) else {
            return false;
        };
        let mut changed = false;
        self.update_folder(folder, |item| {
            if let Some(value) = item.split.as_mut().and_then(|tree| tree.cut(&mut skip))
                && value.to_bits() != ratio.to_bits()
            {
                *value = ratio;
                changed = true;
            }
        });
        changed
    }
}
