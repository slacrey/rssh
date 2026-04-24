use crossterm::{
    cursor::{MoveTo, RestorePosition, SavePosition},
    terminal::{Clear, ClearType},
    QueueableCommand,
};
use itertools::repeat_n;
use std::io::{self, Write};

pub const BAR_FILLED: &str = "█";
pub const BAR_EMPTY: &str = "░";

pub struct TransferProgress {
    pub protocol: &'static str,
    pub filename: String,
    pub transferred: u64,
    pub total: u64,
    pub speed: u64,
}

impl TransferProgress {
    pub fn new(protocol: &'static str, filename: String) -> Self {
        Self {
            protocol,
            filename,
            transferred: 0,
            total: 0,
            speed: 0,
        }
    }

    pub fn percent(&self) -> Option<u8> {
        if self.total == 0 {
            None
        } else {
            let pct = (self.transferred as f64 / self.total as f64) * 100.0;
            Some(pct.clamp(0.0, 100.0) as u8)
        }
    }

    pub fn format_bytes(bytes: u64) -> String {
        const KB: u64 = 1024;
        const MB: u64 = KB * 1024;
        const GB: u64 = MB * 1024;

        if bytes < KB {
            format!("{bytes}B")
        } else if bytes < MB {
            let kb = bytes as f64 / KB as f64;
            format!("{kb:.1}KB")
        } else if bytes < GB {
            let mb = bytes as f64 / MB as f64;
            format!("{mb:.1}MB")
        } else {
            let gb = bytes as f64 / GB as f64;
            format!("{gb:.1}GB")
        }
    }

    pub fn format_speed(&self) -> String {
        if self.speed == 0 {
            "---".to_string()
        } else {
            format!("{}/s", Self::format_bytes(self.speed))
        }
    }

    pub fn eta_seconds(&self) -> Option<u64> {
        if self.speed == 0 || self.total == 0 {
            None
        } else {
            let remaining = self.total.saturating_sub(self.transferred);
            if remaining == 0 {
                Some(0)
            } else {
                Some((remaining + self.speed - 1) / self.speed)
            }
        }
    }

    pub fn render_line(&self, width: u16) -> String {
        let protocol_part = format!("[{}] ", self.protocol);
        let percent_part = match self.percent() {
            Some(p) => format!(" {p:3}% "),
            None => " ---% ".to_string(),
        };
        let bytes_part = format!(
            " {}/{} ",
            Self::format_bytes(self.transferred),
            Self::format_bytes(self.total)
        );
        let speed_part = format!(" {} ", self.format_speed());
        let eta_part = match self.eta_seconds() {
            Some(s) => format!(" ETA: {s}s"),
            None => " ETA: ---s".to_string(),
        };

        let fixed_len = protocol_part.len() + percent_part.len() + 2 + bytes_part.len() + speed_part.len() + eta_part.len();
        let bar_width = (width as usize).saturating_sub(fixed_len).max(4);

        let (filled, empty) = match self.percent() {
            Some(p) => {
                let filled_chars = (p as usize * bar_width) / 100;
                (filled_chars, bar_width - filled_chars)
            }
            None => (0, bar_width),
        };

        let bar: String = repeat_n(BAR_FILLED, filled)
            .chain(repeat_n(BAR_EMPTY, empty))
            .collect();

        format!(
            "{protocol_part}{filename} {percent_part}|{bar}|{bytes_part}{speed_part}{eta_part}",
            filename = self.filename
        )
    }
}

pub fn draw_progress(stdout: &mut io::Stdout, progress: &TransferProgress) -> io::Result<()> {
    let (_, rows) = crossterm::terminal::size()?;
    stdout.queue(SavePosition)?;
    stdout.queue(MoveTo(0, rows.saturating_sub(1)))?;
    stdout.queue(Clear(ClearType::CurrentLine))?;
    let line = progress.render_line(80);
    write!(stdout, "{line}")?;
    stdout.queue(RestorePosition)?;
    stdout.flush()?;
    Ok(())
}

pub fn clear_progress(stdout: &mut io::Stdout) -> io::Result<()> {
    let (_, rows) = crossterm::terminal::size()?;
    stdout.queue(SavePosition)?;
    stdout.queue(MoveTo(0, rows.saturating_sub(1)))?;
    stdout.queue(Clear(ClearType::CurrentLine))?;
    stdout.queue(RestorePosition)?;
    stdout.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes() {
        assert_eq!(TransferProgress::format_bytes(0), "0B");
        assert_eq!(TransferProgress::format_bytes(512), "512B");
        assert_eq!(TransferProgress::format_bytes(1024), "1.0KB");
        assert_eq!(TransferProgress::format_bytes(1024 * 1024), "1.0MB");
        assert_eq!(TransferProgress::format_bytes(1024 * 1024 * 1024), "1.0GB");
    }

    #[test]
    fn test_percent() {
        let mut progress = TransferProgress::new("rz/sz", "test.txt".to_string());
        progress.total = 0;
        assert_eq!(progress.percent(), None);
        progress.total = 100;
        progress.transferred = 45;
        assert_eq!(progress.percent(), Some(45));
    }

    #[test]
    fn test_eta() {
        let mut progress = TransferProgress::new("rz/sz", "test.txt".to_string());
        progress.total = 0;
        progress.speed = 100;
        assert_eq!(progress.eta_seconds(), None);
        progress.total = 500;
        progress.speed = 0;
        assert_eq!(progress.eta_seconds(), None);
        progress.speed = 100;
        progress.transferred = 0;
        assert_eq!(progress.eta_seconds(), Some(5));
    }

    #[test]
    fn test_format_speed() {
        let mut progress = TransferProgress::new("rz/sz", "test.txt".to_string());
        progress.speed = 0;
        assert_eq!(progress.format_speed(), "---");
        progress.speed = 1024 * 1024;
        assert_eq!(progress.format_speed(), "1.0MB/s");
    }

    #[test]
    fn test_render_line() {
        let progress = TransferProgress {
            protocol: "rz/sz",
            filename: "test.txt".to_string(),
            transferred: 45,
            total: 100,
            speed: 10,
        };
        let line = progress.render_line(80);
        assert!(line.contains("[rz/sz]"));
        assert!(line.contains("test.txt"));
        assert!(line.contains("45%"));
    }
}
