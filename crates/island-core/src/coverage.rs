//! Download progress counts each byte once, even when a request is retried.

use std::ops::Range;

#[derive(Debug)]
pub struct Coverage {
    size: u64,
    ranges: Vec<Range<u64>>,
    covered: u64,
}

impl Coverage {
    pub fn new(size: u64) -> Self {
        Self {
            size,
            ranges: Vec::new(),
            covered: 0,
        }
    }

    pub fn restart(&mut self) {
        self.ranges.clear();
        self.covered = 0;
    }

    pub fn add(&mut self, first: u64, length: u64) {
        let end = first.saturating_add(length).min(self.size);
        if first >= end {
            return;
        }

        if let Some(last) = self.ranges.last_mut() {
            if first > last.end {
                self.ranges.push(first..end);
                self.covered += end - first;
                return;
            }
            if first >= last.start {
                // Sequential requests can extend the last range in place.
                self.covered += end.saturating_sub(last.end);
                last.end = last.end.max(end);
                return;
            }
        }

        let start_index = self.ranges.partition_point(|range| range.end < first);
        let end_index =
            start_index + self.ranges[start_index..].partition_point(|range| range.start <= end);
        if start_index == end_index {
            self.ranges.insert(start_index, first..end);
            self.covered += end - first;
            return;
        }

        let start = first.min(self.ranges[start_index].start);
        let end = end.max(self.ranges[end_index - 1].end);
        for range in &self.ranges[start_index..end_index] {
            self.covered -= range.end - range.start;
        }
        self.ranges[start_index] = start..end;
        self.ranges.drain(start_index + 1..end_index);
        self.covered += end - start;
    }

    pub fn covered(&self) -> u64 {
        self.covered
    }

    pub fn is_complete(&self) -> bool {
        self.covered == self.size
    }
}

#[cfg(test)]
mod tests {
    use super::Coverage;

    #[test]
    fn extends_last_range_and_ignores_repeated_bytes() {
        let mut coverage = Coverage::new(10);
        coverage.add(0, 3);
        coverage.add(3, 2);
        assert_eq!(coverage.covered(), 5);
        coverage.add(2, 5);
        coverage.add(1, 3);
        assert_eq!(coverage.covered(), 7);
        assert!(!coverage.is_complete());
    }

    #[test]
    fn fills_gaps_between_out_of_order_ranges() {
        let mut coverage = Coverage::new(20);
        coverage.add(15, 5);
        coverage.add(5, 5);
        coverage.add(0, 3);
        assert_eq!(coverage.covered(), 13);
        coverage.add(3, 2);
        assert_eq!(coverage.covered(), 15);
        coverage.add(8, 9);
        assert_eq!(coverage.covered(), 20);
        assert!(coverage.is_complete());
    }

    #[test]
    fn restarts_and_clamps_at_eof() {
        let mut coverage = Coverage::new(10);
        coverage.add(9, u64::MAX);
        coverage.add(10, 1);
        coverage.add(u64::MAX, 0);
        assert_eq!(coverage.covered(), 1);
        coverage.restart();
        assert_eq!(coverage.covered(), 0);
        assert!(!coverage.is_complete());
        coverage.add(0, u64::MAX);
        assert!(coverage.is_complete());
    }

    #[test]
    fn empty_file_is_complete() {
        let mut coverage = Coverage::new(0);
        coverage.add(0, u64::MAX);
        coverage.restart();
        assert_eq!(coverage.covered(), 0);
        assert!(coverage.is_complete());
    }

    #[test]
    fn covers_the_largest_file_without_overflow() {
        let mut coverage = Coverage::new(u64::MAX);
        coverage.add(u64::MAX - 2, u64::MAX);
        coverage.add(u64::MAX, u64::MAX);
        assert_eq!(coverage.covered(), 2);
        coverage.add(0, u64::MAX - 1);
        assert_eq!(coverage.covered(), u64::MAX);
        assert!(coverage.is_complete());
    }
}
