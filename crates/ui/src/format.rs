use std::time::Duration;

use chrono::{DateTime, Datelike, Local, NaiveDateTime, Utc};
use rust_i18n::t;

const KIB: u64 = 1024;

pub fn integer(value: i64) -> String {
    let digits = group_integer(value.unsigned_abs());
    if value < 0 {
        format!("-{digits}")
    } else {
        digits
    }
}

pub fn percentage(value: u32) -> String {
    percentage_in(value, &rust_i18n::locale())
}

pub fn size(bytes: u64) -> String {
    size_in(bytes, &rust_i18n::locale())
}

pub fn dimensions(width: u32, height: u32) -> String {
    dimensions_in(width, height, &rust_i18n::locale())
}

pub fn aspect_ratio(width: u32, height: u32) -> String {
    aspect_ratio_in(width, height, &rust_i18n::locale())
}

pub fn media_duration(duration: Duration) -> String {
    media_duration_in(duration, &rust_i18n::locale())
}

pub fn elapsed(duration: Duration) -> String {
    elapsed_in(duration, &rust_i18n::locale())
}

pub fn thinking_duration(duration: Duration) -> String {
    thinking_duration_in(duration, &rust_i18n::locale())
}

pub fn relative_time(then: u64, now: u64) -> String {
    relative_time_in(then, now, &rust_i18n::locale())
}

pub fn date(timestamp: u64, now: u64) -> String {
    date_in(timestamp, now, &rust_i18n::locale())
}

pub fn date_time(timestamp: u64, now: u64) -> String {
    date_time_in(timestamp, now, &rust_i18n::locale())
}

pub fn exact_timestamp(timestamp: u64) -> Option<String> {
    Some(
        local_datetime(timestamp)?
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

pub fn cost(amount: f64, currency: &str, estimate: bool) -> String {
    cost_in(amount, currency, estimate, &rust_i18n::locale())
}

pub fn tokens(count: u64) -> String {
    tokens_in(count, &rust_i18n::locale())
}

pub fn frame_rate(frames_per_second: f64) -> String {
    frame_rate_in(frames_per_second, &rust_i18n::locale())
}

pub fn sample_rate(hertz: u32) -> String {
    sample_rate_in(hertz, &rust_i18n::locale())
}

pub fn middle_ellipsis(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 1 {
        return "…".to_owned();
    }
    let keep = max_chars - 1;
    let tail = keep - keep / 3;
    let head = keep - tail;
    let prefix = text.chars().take(head).collect::<String>();
    let suffix = text.chars().skip(count - tail).collect::<String>();
    format!("{prefix}…{suffix}")
}

fn group_integer(value: u64) -> String {
    if value < 1000 {
        value.to_string()
    } else {
        format!("{},{:03}", group_integer(value / 1000), value % 1000)
    }
}

fn percentage_in(value: u32, locale: &str) -> String {
    t!("format.percentage", locale = locale, value = value).into_owned()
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

fn aspect_ratio_in(width: u32, height: u32, locale: &str) -> String {
    let (mut divisor, mut remainder) = (width, height);
    while remainder != 0 {
        (divisor, remainder) = (remainder, divisor % remainder);
    }
    let divisor = divisor.max(1);
    t!(
        "format.aspect_ratio",
        locale = locale,
        width = width / divisor,
        height = height / divisor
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
    if total == 0 {
        t!("format.elapsed.under_second", locale = locale).into_owned()
    } else if total < 60 {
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

fn thinking_duration_in(duration: Duration, locale: &str) -> String {
    if duration.as_secs() == 0 {
        let millis = duration.as_millis();
        return if millis == 0 {
            t!("format.thinking_duration.zero", locale = locale).into_owned()
        } else {
            t!(
                "format.thinking_duration.ms",
                locale = locale,
                count = millis
            )
            .into_owned()
        };
    }
    let total = duration.as_secs();
    if total < 60 {
        return t!(
            "format.thinking_duration.seconds",
            locale = locale,
            seconds = total
        )
        .into_owned();
    }
    let seconds = total % 60;
    let minutes = (total / 60) % 60;
    let hours = total / 3600;
    if hours == 0 {
        return if seconds == 0 {
            t!(
                "format.thinking_duration.minutes",
                locale = locale,
                minutes = minutes
            )
            .into_owned()
        } else {
            t!(
                "format.thinking_duration.minutes_seconds",
                locale = locale,
                minutes = minutes,
                seconds = seconds
            )
            .into_owned()
        };
    }
    let key = match (minutes == 0, seconds == 0) {
        (true, true) => "format.thinking_duration.hours",
        (false, true) => "format.thinking_duration.hours_minutes",
        (true, false) => "format.thinking_duration.hours_seconds",
        (false, false) => "format.thinking_duration.hours_minutes_seconds",
    };
    t!(
        key,
        locale = locale,
        hours = hours,
        minutes = minutes,
        seconds = seconds
    )
    .into_owned()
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
    local_datetime(timestamp)
        .map(|moment| localized_date(moment, now, locale))
        .unwrap_or_default()
}

fn date_time_in(timestamp: u64, now: u64, locale: &str) -> String {
    let Some(moment) = local_datetime(timestamp) else {
        return String::new();
    };
    t!(
        "format.date.time",
        locale = locale,
        date = localized_date(moment, now, locale),
        time = moment.format("%H:%M")
    )
    .into_owned()
}

fn localized_date(moment: NaiveDateTime, now: u64, locale: &str) -> String {
    let month_key = format!("format.month.{}", moment.month());
    let month = t!(&month_key, locale = locale);
    if local_datetime(now).is_some_and(|current| current.year() == moment.year()) {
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
    if count < 1_000_000 {
        let tenths = count / 100 + u64::from(count % 100 >= 50);
        if tenths < 10_000 {
            return t!(
                "format.tokens.magnitude",
                locale = locale,
                value = token_tenths_value(tenths)
            )
            .into_owned();
        }
    }
    let tenths = count / 100_000 + u64::from(count % 100_000 >= 50_000);
    t!(
        "format.tokens.million",
        locale = locale,
        value = token_tenths_value(tenths)
    )
    .into_owned()
}

fn token_tenths_value(tenths: u64) -> String {
    let whole = tenths / 10;
    let fraction = tenths % 10;
    if fraction == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{fraction}")
    }
}

fn frame_rate_in(frames_per_second: f64, locale: &str) -> String {
    t!(
        "format.frame_rate",
        locale = locale,
        value = frames_per_second
    )
    .into_owned()
}

fn sample_rate_in(hertz: u32, locale: &str) -> String {
    if hertz < 1000 {
        t!("format.sample_rate.hz", locale = locale, value = hertz).into_owned()
    } else {
        t!(
            "format.sample_rate.khz",
            locale = locale,
            value = f64::from(hertz) / 1000.0
        )
        .into_owned()
    }
}

fn local_datetime(timestamp: u64) -> Option<NaiveDateTime> {
    let timestamp = i64::try_from(timestamp).ok()?;
    let moment = DateTime::<Utc>::from_timestamp_millis(timestamp)?.with_timezone(&Local);
    moment.naive_utc().checked_add_offset(*moment.offset())
}

#[cfg(test)]
mod tests {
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
    fn integers_group_every_three_digits() {
        assert_eq!(integer(0), "0");
        assert_eq!(integer(999), "999");
        assert_eq!(integer(1000), "1,000");
        assert_eq!(integer(i64::MIN), "-9,223,372,036,854,775,808");
    }

    #[test]
    fn percentage_has_no_space_before_the_sign() {
        for locale in [EN, ZH] {
            assert_eq!(percentage_in(0, locale), "0%");
            assert_eq!(percentage_in(100, locale), "100%");
        }
    }

    #[test]
    fn size_shows_bytes_below_one_kibibyte_and_one_decimal_above() {
        for locale in [EN, ZH] {
            for (bytes, expected) in [
                (0, "0 B"),
                (1, "1 B"),
                (999, "999 B"),
                (1000, "1000 B"),
                (1023, "1023 B"),
                (1024, "1.0 KB"),
                (1536, "1.5 KB"),
                (1024 * 1024, "1.0 MB"),
                (3 * 1024 * 1024 * 1024, "3.0 GB"),
            ] {
                assert_eq!(size_in(bytes, locale), expected);
            }
        }
    }

    #[test]
    fn dimensions_separate_width_and_height_with_a_multiplication_sign() {
        for locale in [EN, ZH] {
            assert_eq!(dimensions_in(0, 1, locale), "0 × 1");
            assert_eq!(dimensions_in(1920, 1080, locale), "1920 × 1080");
        }
    }

    #[test]
    fn aspect_ratio_reduces_dimensions_and_handles_zero() {
        for locale in [EN, ZH] {
            assert_eq!(aspect_ratio_in(1920, 1080, locale), "16:9");
            assert_eq!(aspect_ratio_in(1, 0, locale), "1:0");
            assert_eq!(aspect_ratio_in(0, 0, locale), "0:0");
        }
    }

    #[test]
    fn media_duration_uses_minutes_and_adds_hours_from_one_hour() {
        for locale in [EN, ZH] {
            for (seconds, expected) in [
                (0, "0:00"),
                (1, "0:01"),
                (59, "0:59"),
                (60, "1:00"),
                (3599, "59:59"),
                (3600, "1:00:00"),
            ] {
                assert_eq!(
                    media_duration_in(Duration::from_secs(seconds), locale),
                    expected
                );
            }
        }
    }

    #[test]
    fn elapsed_shows_under_one_second_before_the_first_whole_second() {
        assert_eq!(elapsed_in(Duration::ZERO, EN), "<1 s");
        assert_eq!(elapsed_in(Duration::from_millis(999), EN), "<1 s");
        assert_eq!(elapsed_in(Duration::from_secs(1), EN), "1 s");
        assert_eq!(elapsed_in(Duration::from_secs(59), EN), "59 s");
        assert_eq!(elapsed_in(Duration::from_secs(60), EN), "1 min 0 s");
        assert_eq!(elapsed_in(Duration::from_secs(125), EN), "2 min 5 s");
        assert_eq!(elapsed_in(Duration::ZERO, ZH), "<1 秒");
        assert_eq!(elapsed_in(Duration::from_millis(999), ZH), "<1 秒");
        assert_eq!(elapsed_in(Duration::from_secs(1), ZH), "1 秒");
        assert_eq!(elapsed_in(Duration::from_secs(59), ZH), "59 秒");
        assert_eq!(elapsed_in(Duration::from_secs(60), ZH), "1 分 0 秒");
        assert_eq!(elapsed_in(Duration::from_secs(125), ZH), "2 分 5 秒");
    }

    #[test]
    fn thinking_duration_adapts_from_milliseconds_to_hours() {
        for (duration, english, chinese) in [
            (Duration::ZERO, "< 1 ms", "< 1 毫秒"),
            (Duration::from_millis(1), "1 ms", "1 毫秒"),
            (Duration::from_millis(350), "350 ms", "350 毫秒"),
            (Duration::from_millis(999), "999 ms", "999 毫秒"),
            (Duration::from_secs(1), "1 s", "1 秒"),
            (Duration::from_secs(59), "59 s", "59 秒"),
            (Duration::from_secs(60), "1m", "1 分"),
            (Duration::from_secs(125), "2m 5s", "2 分 5 秒"),
            (Duration::from_secs(3600), "1h", "1 小时"),
            (Duration::from_secs(3605), "1h 5s", "1 小时 5 秒"),
            (Duration::from_secs(3660), "1h 1m", "1 小时 1 分"),
            (Duration::from_secs(3725), "1h 2m 5s", "1 小时 2 分 5 秒"),
        ] {
            assert_eq!(thinking_duration_in(duration, EN), english);
            assert_eq!(thinking_duration_in(duration, ZH), chinese);
        }
    }

    #[test]
    fn relative_time_caps_at_seven_days_and_then_shows_the_date() {
        let now = local_millis(2026, 2, 15, 12);
        let hour = 3_600;
        let day = 24 * hour;
        for (seconds, english, chinese) in [
            (0, "just now", "刚刚"),
            (59, "just now", "刚刚"),
            (60, "1 min ago", "1 分钟前"),
            (hour - 1, "59 min ago", "59 分钟前"),
            (hour, "1 h ago", "1 小时前"),
            (23 * hour, "23 h ago", "23 小时前"),
            (day, "1 d ago", "1 天前"),
            (7 * day - 1, "6 d ago", "6 天前"),
            (7 * day, "Feb 8", "2月8日"),
        ] {
            let then = now - seconds * 1000;
            assert_eq!(relative_time_in(then, now, EN), english);
            assert_eq!(relative_time_in(then, now, ZH), chinese);
        }
        assert_eq!(relative_time_in(now + 60_000, now, EN), "just now");
        assert_eq!(relative_time_in(now + 60_000, now, ZH), "刚刚");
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
        assert_eq!(date_in(last_year, u64::MAX, EN), "Dec 30, 2025");
        assert_eq!(date_in(u64::MAX, january, ZH), "");
    }

    #[test]
    fn date_time_and_exact_timestamp_use_a_24_hour_clock() {
        let timestamp = local_millis(2026, 3, 8, 14) + 5 * 60_000;
        let next_year = local_millis(2027, 1, 2, 12);
        assert_eq!(date_time_in(timestamp, timestamp, EN), "Mar 8, 14:05");
        assert_eq!(date_time_in(timestamp, timestamp, ZH), "3月8日 14:05");
        assert_eq!(date_time_in(timestamp, next_year, EN), "Mar 8, 2026, 14:05");
        assert_eq!(date_time_in(timestamp, next_year, ZH), "2026年3月8日 14:05");
        assert_eq!(
            exact_timestamp(timestamp).as_deref(),
            Some("2026-03-08 14:05")
        );
        assert_eq!(exact_timestamp(u64::MAX), None);
    }

    #[test]
    fn cost_marks_estimates_and_keeps_the_currency_prefix() {
        assert_eq!(cost_in(0.12, "¥", true, ZH), "约 ¥0.12");
        assert_eq!(cost_in(0.02, "$", true, EN), "~$0.02");
        assert_eq!(cost_in(0.02, "$", false, EN), "$0.02");
        assert_eq!(cost_in(0.0, "$", false, EN), "$0.00");
        assert_eq!(cost_in(0.0, "¥", false, ZH), "¥0.00");
    }

    #[test]
    fn tokens_switch_to_k_at_one_thousand() {
        for locale in [EN, ZH] {
            assert_eq!(tokens_in(0, locale), "0");
            assert_eq!(tokens_in(1, locale), "1");
            assert_eq!(tokens_in(999, locale), "999");
            assert_eq!(tokens_in(1000, locale), "1k");
            assert_eq!(tokens_in(1049, locale), "1k");
            assert_eq!(tokens_in(1050, locale), "1.1k");
            assert_eq!(tokens_in(12_400, locale), "12.4k");
            assert_eq!(tokens_in(200_000, locale), "200k");
            assert_eq!(tokens_in(999_949, locale), "999.9k");
        }
    }

    #[test]
    fn tokens_switch_to_m_at_one_million_and_promote_the_rounded_boundary() {
        for locale in [EN, ZH] {
            assert_eq!(tokens_in(999_950, locale), "1M");
            assert_eq!(tokens_in(1_000_000, locale), "1M");
            assert_eq!(tokens_in(1_250_000, locale), "1.3M");
            assert_eq!(tokens_in(2_000_000, locale), "2M");
        }
    }

    #[test]
    fn middle_ellipsis_keeps_the_end_of_long_paths() {
        assert_eq!(middle_ellipsis("short", 12), "short");
        assert_eq!(
            middle_ellipsis("/private/var/folders/8w/2bt_openflow-semantic-sample", 28),
            "/private/…ow-semantic-sample"
        );
        assert_eq!(middle_ellipsis("一二三四五六", 5), "一…四五六");
        assert_eq!(middle_ellipsis("abc", 1), "…");
    }

    #[test]
    fn frame_and_sample_rates_show_the_unit() {
        for locale in [EN, ZH] {
            assert_eq!(frame_rate_in(0.0, locale), "0 fps");
            assert_eq!(frame_rate_in(24.0, locale), "24 fps");
            assert_eq!(frame_rate_in(29.97, locale), "29.97 fps");
            assert_eq!(sample_rate_in(0, locale), "0 Hz");
            assert_eq!(sample_rate_in(999, locale), "999 Hz");
            assert_eq!(sample_rate_in(1000, locale), "1 kHz");
            assert_eq!(sample_rate_in(44_100, locale), "44.1 kHz");
        }
    }
}
