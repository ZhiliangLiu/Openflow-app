use std::time::Duration;

use chrono::{DateTime, Datelike, Local, Utc};
use rust_i18n::t;

const KIB: u64 = 1024;

pub fn size(bytes: u64) -> String {
    size_in(bytes, &*rust_i18n::locale())
}

pub fn dimensions(width: u32, height: u32) -> String {
    dimensions_in(width, height, &*rust_i18n::locale())
}

pub fn media_duration(duration: Duration) -> String {
    media_duration_in(duration, &*rust_i18n::locale())
}

pub fn elapsed(duration: Duration) -> String {
    elapsed_in(duration, &*rust_i18n::locale())
}

pub fn relative_time(then: u64, now: u64) -> String {
    relative_time_in(then, now, &*rust_i18n::locale())
}

pub fn date(timestamp: u64, now: u64) -> String {
    date_in(timestamp, now, &*rust_i18n::locale())
}

pub fn cost(amount: f64, currency: &str, estimate: bool) -> String {
    cost_in(amount, currency, estimate, &*rust_i18n::locale())
}

pub fn tokens(count: u64) -> String {
    tokens_in(count, &*rust_i18n::locale())
}

fn size_in(bytes: u64, locale: &str) -> String {
    if bytes < KIB {
        return t!("format.size.bytes", locale = locale, value = bytes).into_owned();
    }
    let mut value = bytes as f64;
    let mut divisions = 0;
    while value >= KIB as f64 && divisions < 3 {
        value /= KIB as f64;
        divisions += 1;
    }
    let unit = match divisions {
        1 => "format.size.kb",
        2 => "format.size.mb",
        _ => "format.size.gb",
    };
    t!(unit, locale = locale, value = format!("{value:.1}")).into_owned()
}

fn dimensions_in(width: u32, height: u32, locale: &str) -> String {
    t!(
        "format.dimensions",
        locale = locale,
        width = width,
        height = height
    )
    .into_owned()
}

fn media_duration_in(duration: Duration, locale: &str) -> String {
    let total = duration.as_secs();
    let seconds = total % 60;
    let minutes = (total / 60) % 60;
    let hours = total / 3600;
    if hours > 0 {
        t!(
            "format.media_duration.hours",
            locale = locale,
            hours = hours,
            minutes = format!("{minutes:02}"),
            seconds = format!("{seconds:02}")
        )
        .into_owned()
    } else {
        t!(
            "format.media_duration.minutes_seconds",
            locale = locale,
            minutes = minutes,
            seconds = format!("{seconds:02}")
        )
        .into_owned()
    }
}

fn elapsed_in(duration: Duration, locale: &str) -> String {
    let total = duration.as_secs();
    if total < 60 {
        t!("format.elapsed.seconds", locale = locale, count = total).into_owned()
    } else {
        t!(
            "format.elapsed.minutes_seconds",
            locale = locale,
            minutes = total / 60,
            seconds = total % 60
        )
        .into_owned()
    }
}

fn relative_time_in(then: u64, now: u64, locale: &str) -> String {
    let minutes = now.saturating_sub(then) / 60_000;
    if minutes < 1 {
        t!("format.relative.just_now", locale = locale).into_owned()
    } else if minutes < 60 {
        t!("format.relative.minutes", locale = locale, count = minutes).into_owned()
    } else if minutes < 60 * 24 {
        t!(
            "format.relative.hours",
            locale = locale,
            count = minutes / 60
        )
        .into_owned()
    } else if minutes < 60 * 24 * 7 {
        t!(
            "format.relative.days",
            locale = locale,
            count = minutes / (60 * 24)
        )
        .into_owned()
    } else {
        date_in(then, now, locale)
    }
}

fn date_in(timestamp: u64, now: u64, locale: &str) -> String {
    let Some(moment) = local_datetime(timestamp) else {
        return String::new();
    };
    let current_year = local_datetime(now)
        .map(|value| value.year())
        .unwrap_or_else(|| moment.year());
    let month_key = format!("format.month.{}", moment.month());
    let month = t!(&month_key, locale = locale).into_owned();
    if moment.year() == current_year {
        t!(
            "format.date.month_day",
            locale = locale,
            month = month,
            day = moment.day()
        )
        .into_owned()
    } else {
        t!(
            "format.date.year_month_day",
            locale = locale,
            month = month,
            day = moment.day(),
            year = moment.year()
        )
        .into_owned()
    }
}

fn cost_in(amount: f64, currency: &str, estimate: bool, locale: &str) -> String {
    let value = t!(
        "format.cost.amount",
        locale = locale,
        currency = currency,
        amount = format!("{amount:.2}")
    )
    .into_owned();
    if estimate {
        t!("format.cost.estimate", locale = locale, amount = value).into_owned()
    } else {
        value
    }
}

fn tokens_in(count: u64, locale: &str) -> String {
    if count < 1000 {
        return t!("format.tokens.count", locale = locale, value = count).into_owned();
    }
    let value = format!("{:.1}", count as f64 / 1000.0);
    t!(
        "format.tokens.magnitude",
        locale = locale,
        value = value.trim_end_matches(".0")
    )
    .into_owned()
}

fn local_datetime(timestamp: u64) -> Option<DateTime<Local>> {
    let timestamp = i64::try_from(timestamp).ok()?;
    let moment = DateTime::<Utc>::from_timestamp_millis(timestamp)?;
    Some(moment.with_timezone(&Local))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use chrono::TimeZone as _;

    use super::*;

    const EN: &str = "en";
    const ZH: &str = "zh-CN";

    fn local_millis(year: i32, month: u32, day: u32, hour: u32) -> u64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, 0, 0)
            .single()
            .expect("local timestamp")
            .timestamp_millis() as u64
    }

    #[test]
    fn size_shows_bytes_below_one_kibibyte_and_one_decimal_above() {
        assert_eq!(size_in(0, EN), "0 B");
        assert_eq!(size_in(1, EN), "1 B");
        assert_eq!(size_in(999, EN), "999 B");
        assert_eq!(size_in(1000, EN), "1000 B");
        assert_eq!(size_in(1023, EN), "1023 B");
        assert_eq!(size_in(1024, EN), "1.0 KB");
        assert_eq!(size_in(1023, ZH), "1023 B");
        assert_eq!(size_in(1024, ZH), "1.0 KB");
        assert_eq!(size_in(1536, ZH), "1.5 KB");
        assert_eq!(size_in(1024 * 1024, EN), "1.0 MB");
        assert_eq!(size_in(1024 * 1024 * 3 / 2, ZH), "1.5 MB");
        assert_eq!(size_in(3 * 1024 * 1024 * 1024, EN), "3.0 GB");
    }

    #[test]
    fn dimensions_separate_width_and_height_with_a_multiplication_sign() {
        assert_eq!(dimensions_in(1920, 1080, EN), "1920 × 1080");
        assert_eq!(dimensions_in(1920, 1080, ZH), "1920 × 1080");
    }

    #[test]
    fn media_duration_uses_minutes_and_adds_hours_from_one_hour() {
        assert_eq!(media_duration_in(Duration::ZERO, EN), "0:00");
        assert_eq!(media_duration_in(Duration::from_secs(12), EN), "0:12");
        assert_eq!(media_duration_in(Duration::from_secs(59), ZH), "0:59");
        assert_eq!(media_duration_in(Duration::from_secs(60), EN), "1:00");
        assert_eq!(
            media_duration_in(Duration::from_secs(3600 + 2 * 60 + 5), ZH),
            "1:02:05"
        );
    }

    #[test]
    fn elapsed_switches_from_seconds_to_minutes_at_sixty_seconds() {
        assert_eq!(elapsed_in(Duration::ZERO, EN), "0 s");
        assert_eq!(elapsed_in(Duration::from_secs(59), EN), "59 s");
        assert_eq!(elapsed_in(Duration::from_secs(60), EN), "1 min 0 s");
        assert_eq!(elapsed_in(Duration::from_secs(125), EN), "2 min 5 s");
        assert_eq!(elapsed_in(Duration::ZERO, ZH), "0 秒");
        assert_eq!(elapsed_in(Duration::from_secs(59), ZH), "59 秒");
        assert_eq!(elapsed_in(Duration::from_secs(60), ZH), "1 分 0 秒");
        assert_eq!(elapsed_in(Duration::from_secs(125), ZH), "2 分 5 秒");
    }

    #[test]
    fn relative_time_caps_at_seven_days_and_then_shows_the_date() {
        let now = local_millis(2026, 3, 8, 12);
        let minute = 60_000;
        assert_eq!(relative_time_in(now - 30_000, now, EN), "just now");
        assert_eq!(relative_time_in(now - 59_000, now, ZH), "刚刚");
        assert_eq!(relative_time_in(now - minute, now, EN), "1 min ago");
        assert_eq!(relative_time_in(now - 5 * minute, now, ZH), "5 分钟前");
        assert_eq!(
            relative_time_in(now - 23 * 60 * minute, now, EN),
            "23 h ago"
        );
        assert_eq!(relative_time_in(now - 24 * 60 * minute, now, ZH), "1 天前");
        assert_eq!(
            relative_time_in(now - 6 * 24 * 60 * minute, now, EN),
            "6 d ago"
        );
        assert_eq!(
            relative_time_in(now - 7 * 24 * 60 * minute, now, EN),
            "Mar 1"
        );
        assert_eq!(
            relative_time_in(now - 7 * 24 * 60 * minute, now, ZH),
            "3月1日"
        );
        assert_eq!(relative_time_in(now + minute, now, EN), "just now");
    }

    #[test]
    fn date_omits_the_year_only_within_the_current_year() {
        let now = local_millis(2026, 3, 8, 12);
        let march_eighth = local_millis(2026, 3, 8, 9);
        assert_eq!(date_in(march_eighth, now, EN), "Mar 8");
        assert_eq!(date_in(march_eighth, now, ZH), "3月8日");
        let last_year = local_millis(2025, 12, 30, 9);
        let january = local_millis(2026, 1, 2, 9);
        assert_eq!(date_in(last_year, january, EN), "Dec 30, 2025");
        assert_eq!(date_in(last_year, january, ZH), "2025年12月30日");
    }

    #[test]
    fn cost_marks_estimates_and_keeps_the_currency_prefix() {
        assert_eq!(cost_in(0.12, "¥", true, ZH), "约 ¥0.12");
        assert_eq!(cost_in(0.02, "$", true, EN), "~$0.02");
        assert_eq!(cost_in(0.02, "$", false, EN), "$0.02");
        assert_eq!(cost_in(0.0, "¥", false, ZH), "¥0.00");
    }

    #[test]
    fn tokens_switch_to_k_at_one_thousand() {
        assert_eq!(tokens_in(0, EN), "0");
        assert_eq!(tokens_in(999, EN), "999");
        assert_eq!(tokens_in(1000, EN), "1k");
        assert_eq!(tokens_in(1280, EN), "1.3k");
        assert_eq!(tokens_in(12400, ZH), "12.4k");
        assert_eq!(tokens_in(1000, ZH), "1k");
    }
}
