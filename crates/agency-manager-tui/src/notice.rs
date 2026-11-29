//! A single-line notice that keeps the terminal's default background.
//!
//! promptui's notice widget paints `Theme::element_bg` behind the message.
//! The dashboard uses the terminal background everywhere except for the
//! selected table row, so this local widget renders the same level label and
//! message without a background fill.

use std::time::{Duration, Instant};

use promptui_core::theme::Theme;
use promptui_core::widgets::notice::NoticeLevel;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

/// Default display duration: 5 seconds.
const DEFAULT_DURATION: Duration = Duration::from_secs(5);

pub struct Notice {
    theme: Theme,
    active: Option<ActiveNotice>,
    duration: Duration,
}

struct ActiveNotice {
    message: String,
    level: NoticeLevel,
    shown_at: Instant,
}

impl Notice {
    pub fn new(theme: Theme) -> Self {
        Self {
            theme,
            active: None,
            duration: DEFAULT_DURATION,
        }
    }

    /// Show a notice, replacing any visible one.
    pub fn show(&mut self, level: NoticeLevel, message: impl Into<String>) {
        self.active = Some(ActiveNotice {
            message: message.into(),
            level,
            shown_at: Instant::now(),
        });
    }

    /// Dismiss the notice after its display duration.
    pub fn tick(&mut self) {
        if let Some(active) = &self.active
            && active.shown_at.elapsed() >= self.duration
        {
            self.active = None;
        }
    }

    pub fn is_visible(&self) -> bool {
        self.active.is_some()
    }

    pub fn dismiss(&mut self) {
        self.active = None;
    }
}

impl Widget for &Notice {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let Some(active) = &self.active else {
            return;
        };
        if area.width == 0 || area.height == 0 {
            return;
        }

        let color = active.level.color(&self.theme);
        let line = Line::from(vec![
            Span::styled(
                "▎ ",
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                active.level.label(),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(&active.message, Style::default().fg(self.theme.text)),
        ]);
        Paragraph::new(line)
            .alignment(Alignment::Right)
            .render(Rect::new(area.x, area.y, area.width, 1), buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_does_not_paint_a_background() {
        let theme = Theme::default();
        let mut notice = Notice::new(theme);
        notice.show(NoticeLevel::Warn, "watch out");
        let area = Rect::new(0, 0, 40, 2);
        let mut buf = Buffer::empty(area);
        (&notice).render(area, &mut buf);

        for cell in &buf.content {
            assert_eq!(cell.bg, ratatui::style::Color::Reset);
        }
    }

    #[test]
    fn a_notice_expires() {
        let mut notice = Notice::new(Theme::default());
        notice.show(NoticeLevel::Info, "hello");
        assert!(notice.is_visible());
        notice.duration = Duration::ZERO;
        notice.tick();
        assert!(!notice.is_visible());
    }
}
