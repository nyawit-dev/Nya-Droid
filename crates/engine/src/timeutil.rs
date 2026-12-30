//! Zero-dependency local wall-clock time helper for real-time status bar,
//! lock screen, at-a-glance widget, and analog/digital clock app.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalClock {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    /// 0 = Sunday .. 6 = Saturday
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl LocalClock {
    pub fn now() -> Self {
        #[cfg(target_os = "windows")]
        {
            #[repr(C)]
            struct SystemTime {
                w_year: u16,
                w_month: u16,
                w_day_of_week: u16,
                w_day: u16,
                w_hour: u16,
                w_minute: u16,
                w_second: u16,
                w_milliseconds: u16,
            }
            #[link(name = "kernel32")]
            extern "system" {
                fn GetLocalTime(st: *mut SystemTime);
            }
            let mut st = SystemTime {
                w_year: 2026,
                w_month: 1,
                w_day_of_week: 0,
                w_day: 1,
                w_hour: 12,
                w_minute: 0,
                w_second: 0,
                w_milliseconds: 0,
            };
            unsafe { GetLocalTime(&mut st) };
            Self {
                year: st.w_year as u32,
                month: st.w_month as u32,
                day: st.w_day as u32,
                weekday: st.w_day_of_week as u32,
                hour: st.w_hour as u32,
                minute: st.w_minute as u32,
                second: st.w_second as u32,
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let days = secs / 86_400;
            let rem = secs % 86_400;
            let hour = (rem / 3600) as u32;
            let minute = ((rem % 3600) / 60) as u32;
            let second = (rem % 60) as u32;
            // Unix epoch 1970-01-01 was Thursday (4)
            let weekday = ((days + 4) % 7) as u32;
            let (year, month, day) = civil_from_days(days as i64);
            Self {
                year,
                month,
                day,
                weekday,
                hour,
                minute,
                second,
            }
        }
    }

    pub fn hh_mm(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    pub fn hh_mm_ss(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    pub fn short_date(&self) -> String {
        const WDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let wd = WDAYS[(self.weekday as usize) % 7];
        let mo = MONTHS[(self.month.saturating_sub(1) as usize) % 12];
        format!("{wd}, {mo} {}", self.day)
    }
}

#[cfg(not(target_os = "windows"))]
fn civil_from_days(z: i64) -> (u32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as u32, m as u32, d as u32)
}
