use kaze_calendar::calendar_types::CalendarEvent;
use kaze_ui::{
    geometry::{Point, Rect},
    input::InputEvent,
    paint::DrawCommand,
    palette::Palette,
    style::ThemeStyle,
    UiRoot,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarAction {
    PreviousMonth,
    NextMonth,
    PreviousYear,
    NextYear,
    JumpToday,
    SelectDay(u8),
}
#[derive(Clone, Debug, Default)]
pub struct CalendarPanel {
    pub year: i32,
    pub month: u8,
    pub selected_day: u8,
    pub events: Vec<CalendarEvent>,
}
impl CalendarPanel {
    pub fn event_passed(event: &CalendarEvent, now_unix: i64) -> bool {
        if event.all_day {
            event.end.max(event.start.saturating_add(86400)) <= now_unix
        } else {
            event.end <= now_unix
        }
    }
    pub fn navigate(&mut self, key: &str) -> Option<CalendarAction> {
        self.navigate_with_modifiers(key, false)
    }
    pub fn navigate_with_modifiers(&mut self, key: &str, shift: bool) -> Option<CalendarAction> {
        let shift_days = |this: &mut Self, delta: i64| -> CalendarAction {
            let max_cur = Self::days_in_month(this.year, this.month);
            let cur_day = this.selected_day.clamp(1, max_cur);
            let next_days = Self::days_from_civil(this.year, this.month.clamp(1, 12), cur_day)
                .saturating_add(delta);
            let (year, month, day) = Self::civil_from_days(next_days);
            this.year = year;
            this.month = month;
            this.selected_day = day;
            CalendarAction::SelectDay(day)
        };
        match key {
            "ArrowLeft" | "Left" => Some(shift_days(self, -1)),
            "ArrowRight" | "Right" => Some(shift_days(self, 1)),
            "ArrowUp" | "Up" => Some(shift_days(self, -7)),
            "ArrowDown" | "Down" => Some(shift_days(self, 7)),
            "t" | "T" | "Home" => Some(CalendarAction::JumpToday),
            "[" | "bracketleft" => Some(CalendarAction::PreviousMonth),
            "]" | "bracketright" => Some(CalendarAction::NextMonth),
            "PageUp" | "Page_Up" | "Prior" => Some(if shift {
                CalendarAction::PreviousYear
            } else {
                CalendarAction::PreviousMonth
            }),
            "PageDown" | "Page_Down" | "Next" => Some(if shift {
                CalendarAction::NextYear
            } else {
                CalendarAction::NextMonth
            }),
            _ => None,
        }
    }
    fn days_in_month(year: i32, month: u8) -> u8 {
        match month {
            2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
    fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
        let year = year - i32::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let month = month as i32;
        let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day as i32 - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        (era * 146097 + day_of_era - 719468) as i64
    }
    fn civil_from_days(days: i64) -> (i32, u8, u8) {
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let day_of_era = z - era * 146097;
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146096) / 365;
        let year = year_of_era + era * 400;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_prime = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
        let month = month_prime + if month_prime < 10 { 3 } else { -9 };
        (
            (year + i64::from(month <= 2)) as i32,
            month as u8,
            day as u8,
        )
    }
    pub fn jump_to_today(&mut self, year: i32, month: u8, day: u8) {
        self.year = year;
        self.month = month.clamp(1, 12);
        self.selected_day = day.clamp(1, Self::days_in_month(self.year, self.month));
    }
    pub fn shift_month(&mut self, delta: i32) {
        let total = self.year.saturating_mul(12) + i32::from(self.month.clamp(1, 12)) - 1 + delta;
        self.year = total.div_euclid(12);
        self.month = (total.rem_euclid(12) + 1) as u8;
        self.selected_day = self
            .selected_day
            .clamp(1, Self::days_in_month(self.year, self.month));
    }
    pub fn handle_pointer(&mut self, event: InputEvent, bounds: Rect) -> bool {
        let (x, y, pressed) = match event {
            InputEvent::Press { position, button } if button == 1 || button == 0x110 => {
                (position.x, position.y, true)
            }
            InputEvent::Scroll { dy, .. } if dy != 0.0 => {
                self.shift_month(if dy > 0.0 { 1 } else { -1 });
                return true;
            }
            _ => return false,
        };
        if x < bounds.x
            || x >= bounds.x + bounds.width
            || y < bounds.y
            || y >= bounds.y + bounds.height
        {
            return false;
        }
        if y < bounds.y + 48.0 {
            if x < bounds.x + 52.0 {
                self.month = self.month.clamp(1, 12).saturating_sub(1);
                if self.month == 0 {
                    self.month = 12;
                    self.year = self.year.saturating_sub(1);
                }
                self.selected_day = self
                    .selected_day
                    .min(Self::days_in_month(self.year, self.month));
                return true;
            }
            if x >= bounds.x + bounds.width - 52.0 {
                self.month = self.month.clamp(1, 12).saturating_add(1);
                if self.month > 12 {
                    self.month = 1;
                    self.year = self.year.saturating_add(1);
                }
                self.selected_day = self
                    .selected_day
                    .min(Self::days_in_month(self.year, self.month));
                return true;
            }
        }
        if pressed && y >= bounds.y + 70.0 {
            let col = ((x - bounds.x) / (bounds.width / 7.0).max(1.0)) as usize;
            let row = ((y - bounds.y - 70.0) / 34.0) as usize;
            let first = (Self::days_from_civil(self.year, self.month.clamp(1, 12), 1) + 3)
                .rem_euclid(7) as usize;
            let day = (row * 7 + col + 1) as isize - first as isize;
            if day > 0 && day <= Self::days_in_month(self.year, self.month.clamp(1, 12)) as isize {
                self.selected_day = day as u8;
                return true;
            }
        }
        false
    }
    pub fn render(&self, style: &ThemeStyle, bounds: Rect) -> (UiRoot, kaze_ui::DrawList) {
        let p = Palette::from_theme_style(style);
        let year = if self.year == 0 { 2025 } else { self.year };
        let month = self.month.clamp(1, 12);
        let first = (Self::days_from_civil(year, month, 1) + 3).rem_euclid(7) as usize;
        let days = Self::days_in_month(year, month);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|v| v.as_secs() as i64)
            .unwrap_or(0);
        let (today_year, today_month, today_day) = Self::civil_from_days(now.div_euclid(86400));
        let mut draw = kaze_ui::DrawList::default();
        draw.push(DrawCommand::Shadow {
            rect: bounds,
            color: Palette::with_alpha(p.shadow, 0.48),
            blur: 18.0,
            offset_x: 0.0,
            offset_y: 6.0,
        });
        draw.push_pill(
            bounds,
            20.0,
            Palette::with_alpha(p.surface, 0.94),
            Some(p.outline_variant),
        );
        let left = Rect {
            x: bounds.x + 10.0,
            y: bounds.y + 8.0,
            width: 30.0,
            height: 30.0,
        };
        let right = Rect {
            x: bounds.x + bounds.width - 40.0,
            y: bounds.y + 8.0,
            width: 30.0,
            height: 30.0,
        };
        for (id, rect, icon) in [
            ("previous-month", left, "chevron-left"),
            ("next-month", right, "chevron-right"),
        ] {
            draw.push_hit(id, rect);
            draw.push_pill(rect, 15.0, p.surface_container_high, None);
            draw.push(DrawCommand::Icon {
                rect,
                name: icon.into(),
                color: p.on_surface,
            });
        }
        let title = format!(
            "{} {}",
            [
                "",
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December"
            ][month as usize],
            year
        );
        draw.push(DrawCommand::Text {
            origin: Point {
                x: bounds.x + 54.0,
                y: bounds.y + 16.0,
            },
            text: title,
            color: p.on_surface,
            size: 16.0,
        });
        let col_width = bounds.width / 7.0;
        for (col, name) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
            .into_iter()
            .enumerate()
        {
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: bounds.x + col as f32 * col_width + 5.0,
                    y: bounds.y + 49.0,
                },
                text: name.into(),
                color: p.on_surface_variant,
                size: 11.0,
            });
        }
        for day in 1..=days {
            let index = first + day as usize - 1;
            let col = index % 7;
            let row = index / 7;
            let rect = Rect {
                x: bounds.x + col as f32 * col_width + (col_width - 28.0) / 2.0,
                y: bounds.y + 68.0 + row as f32 * 34.0,
                width: 28.0,
                height: 28.0,
            };
            draw.push_hit(format!("day:{day}"), rect);
            let today = year == today_year && month == today_month && day == today_day;
            if day == self.selected_day {
                draw.push_pill(rect, 14.0, p.primary, None);
            } else if today {
                draw.push_pill(rect, 14.0, p.surface_container, Some(p.primary));
            }
            draw.push(DrawCommand::Text {
                origin: Point {
                    x: rect.x + 8.0,
                    y: rect.y + (rect.height - 12.0 * 1.25).max(0.0) * 0.5,
                },
                text: day.to_string(),
                color: if day == self.selected_day {
                    p.on_primary
                } else if today {
                    p.primary
                } else {
                    p.on_surface
                },
                size: 12.0,
            });
            let start = Self::days_from_civil(year, month, day) * 86400;
            if self
                .events
                .iter()
                .any(|event| event.start < start + 86400 && event.end >= start)
            {
                draw.push(DrawCommand::FillRect {
                    rect: Rect {
                        x: rect.x + 12.0,
                        y: rect.y + 25.0,
                        width: 4.0,
                        height: 4.0,
                    },
                    color: p.primary,
                    radius: 2.0,
                });
            }
        }
        (UiRoot::new(), draw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_navigate_with_modifiers_handles_today_months_and_years() {
        let mut cal = CalendarPanel {
            year: 2026,
            month: 6,
            selected_day: 15,
            events: Vec::new(),
        };
        assert_eq!(cal.navigate("t"), Some(CalendarAction::JumpToday));
        assert_eq!(cal.navigate("T"), Some(CalendarAction::JumpToday));
        assert_eq!(cal.navigate("Home"), Some(CalendarAction::JumpToday));
        assert_eq!(cal.navigate("["), Some(CalendarAction::PreviousMonth));
        assert_eq!(cal.navigate("]"), Some(CalendarAction::NextMonth));
        assert_eq!(
            cal.navigate_with_modifiers("Page_Up", false),
            Some(CalendarAction::PreviousMonth)
        );
        assert_eq!(
            cal.navigate_with_modifiers("Page_Up", true),
            Some(CalendarAction::PreviousYear)
        );
        assert_eq!(
            cal.navigate_with_modifiers("Page_Down", false),
            Some(CalendarAction::NextMonth)
        );
        assert_eq!(
            cal.navigate_with_modifiers("Page_Down", true),
            Some(CalendarAction::NextYear)
        );
    }
}
