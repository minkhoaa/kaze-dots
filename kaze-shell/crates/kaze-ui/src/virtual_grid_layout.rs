use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq)]
pub struct GridSection {
    pub first_index: usize,
    pub end_index: usize,
    pub first_row: usize,
    pub rows: usize,
    pub top: f32,
    pub items_top: f32,
}

#[derive(Clone, Debug)]
pub struct VirtualGridLayout {
    sections: Vec<GridSection>,
    columns: usize,
    rows: usize,
    stride: f32,
    height: f32,
    grouped: bool,
}

impl Default for VirtualGridLayout {
    fn default() -> Self {
        Self {
            sections: Vec::new(),
            columns: 1,
            rows: 0,
            stride: 1.0,
            height: 0.0,
            grouped: false,
        }
    }
}

impl VirtualGridLayout {
    pub fn new(
        count: usize,
        columns: usize,
        cell_height: f32,
        row_gap: f32,
        starts: &[usize],
        header_height: f32,
    ) -> Result<Self, &'static str> {
        let mut layout = Self::default();
        layout.reset(count, columns, cell_height, row_gap, starts, header_height)?;
        Ok(layout)
    }

    pub fn reset(
        &mut self,
        count: usize,
        columns: usize,
        cell_height: f32,
        row_gap: f32,
        starts: &[usize],
        header_height: f32,
    ) -> Result<(), &'static str> {
        if columns == 0
            || !cell_height.is_finite()
            || cell_height < 0.0
            || !row_gap.is_finite()
            || row_gap < 0.0
            || !header_height.is_finite()
            || header_height < 0.0
        {
            return Err("invalid grid geometry");
        }
        if !starts.is_empty() && (starts[0] != 0 || starts[starts.len() - 1] >= count) {
            return Err("grid sections must start at zero and name existing items");
        }
        if starts.windows(2).any(|pair| pair[1] <= pair[0]) {
            return Err("grid sections must be strictly increasing");
        }

        self.sections.clear();
        self.columns = columns;
        self.stride = cell_height + row_gap;
        self.rows = 0;
        self.height = 0.0;
        self.grouped = !starts.is_empty();
        if count == 0 {
            return Ok(());
        }

        let section_count = if starts.is_empty() { 1 } else { starts.len() };
        self.sections.reserve(section_count);
        for i in 0..section_count {
            let begin = if starts.is_empty() { 0 } else { starts[i] };
            let end = if i + 1 == section_count {
                count
            } else {
                starts[i + 1]
            };
            if end <= begin {
                return Err("grid sections must be strictly increasing");
            }
            let section_rows = 1 + (end - begin - 1) / columns;
            let items_top = self.height + if self.grouped { header_height } else { 0.0 };
            self.sections.push(GridSection {
                first_index: begin,
                end_index: end,
                first_row: self.rows,
                rows: section_rows,
                top: self.height,
                items_top,
            });
            self.rows += section_rows;
            self.height = items_top + section_rows as f32 * self.stride;
        }
        self.height -= row_gap;
        Ok(())
    }

    pub fn grouped(&self) -> bool {
        self.grouped
    }

    pub fn row_count(&self) -> usize {
        self.rows
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    pub fn sections(&self) -> &[GridSection] {
        &self.sections
    }

    pub fn section_for_row(&self, row: usize) -> Option<&GridSection> {
        self.sections
            .partition_point(|section| section.first_row <= row)
            .checked_sub(1)
            .and_then(|index| self.sections.get(index))
            .filter(|section| row - section.first_row < section.rows)
    }

    pub fn section_for_index(&self, index: usize) -> Option<&GridSection> {
        self.sections
            .partition_point(|section| section.first_index <= index)
            .checked_sub(1)
            .and_then(|position| self.sections.get(position))
            .filter(|section| index < section.end_index)
    }

    pub fn row_for_index(&self, index: usize) -> Option<usize> {
        let section = self.section_for_index(index)?;
        Some(section.first_row + (index - section.first_index) / self.columns)
    }

    pub fn column_for_index(&self, index: usize) -> Option<usize> {
        let section = self.section_for_index(index)?;
        Some((index - section.first_index) % self.columns)
    }

    pub fn row_top(&self, row: usize) -> Option<f32> {
        let section = self.section_for_row(row)?;
        Some(section.items_top + (row - section.first_row) as f32 * self.stride)
    }

    pub fn row_at(&self, y: f32) -> usize {
        if self.rows == 0 || self.stride <= 0.0 {
            return 0;
        }
        let after = self.sections.partition_point(|section| section.top <= y);
        let section = &self.sections[after.saturating_sub(1)];
        let local = (((y - section.items_top) / self.stride).floor().max(0.0)) as usize;
        section.first_row + local.min(section.rows - 1)
    }

    pub fn index_at(&self, row: usize, column: usize) -> Option<usize> {
        if row >= self.rows || column >= self.columns {
            return None;
        }
        let section = self.section_for_row(row)?;
        let row_offset = row.checked_sub(section.first_row)?;
        if row_offset >= section.rows {
            return None;
        }
        let item_offset = row_offset.checked_mul(self.columns)?;
        let available = section.end_index.checked_sub(section.first_index)?;
        if item_offset >= available || column >= available - item_offset {
            return None;
        }
        section
            .first_index
            .checked_add(item_offset)?
            .checked_add(column)
    }

    pub fn compare_section_tops(&self, y: f32, section: &GridSection) -> Ordering {
        section.top.partial_cmp(&y).unwrap_or(Ordering::Equal)
    }
}
