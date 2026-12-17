use crate::{
    led::{Leds, parse_hex},
    led_midi::{MusicLook, Rgb, hue_of, vivid},
    music::{Music, PlayingCover},
    plugins::Host,
    settings::{LedSettings, MusicLedMode, Store},
    vpn::{Proxy, Route},
};
use base64::Engine as _;
use std::{io::{self, Cursor}, net::IpAddr, sync::Arc, time::{Duration, Instant}};

const FALLBACK: Rgb = [0.08, 0.46, 1.0];
/// Чёрно-белая обложка: тогда и подсветка белая.
pub const WHITE: Rgb = [1.0, 1.0, 1.0];
const MAX_BYTES: usize = 2 * 1024 * 1024;
type Palette = Vec<Rgb>;

/// Берёт топ 1–3 реальных цвета с обложки по убыванию заметности.
/// Без синтеза и придумывания контрастных оттенков: цвета могут быть похожими,
/// а если на обложке нашлось меньше цветов, чем запрошено — используются только они.
fn expand(palette: &[Rgb], count: usize) -> ([Rgb; 3], usize) {
    if palette.first() == Some(&WHITE) {
        return ([WHITE; 3], 1);
    }
    let limit = count.clamp(1, 3);
    let mut colors: Vec<Rgb> = palette
        .iter()
        .copied()
        .filter(|&c| hue_of(c).is_some())
        .take(limit)
        .collect();
    if colors.is_empty() {
        colors.push(vivid(hue_of(FALLBACK).unwrap_or(215.0)));
    }
    let used = colors.len();
    (std::array::from_fn(|i| colors[i.min(used - 1)]), used)
}

fn look(settings: &LedSettings, colors: [Rgb; 3], count: usize, rainbow: bool) -> MusicLook {
    MusicLook {
        colors,
        count,
        brightness: settings.music_brightness.clamp(5, 100),
        ring_enabled: settings.music,
        rainbow,
        display: settings.music_display,
        alice: (settings.music_mode == MusicLedMode::Alice).then_some(settings.alice_preset),
    }
}

pub async fn follow(music: Arc<Music>, store: Store, host: Arc<Host>, proxy: Arc<Proxy>, leds: Arc<Leds>) {
    let mut tick = tokio::time::interval(Duration::from_millis(400));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_cover = None;
    let mut last_title = String::new();
    let mut palette = None::<Palette>;
    let mut previous = None::<(Palette, Instant)>;
    let mut pending = None::<tokio::task::JoinHandle<Option<Palette>>>;
    let mut retry_at = Instant::now();
    loop {
        tick.tick().await;
        let settings = store.led_for();
        let playing_now = music.playing();
        let ring_active = settings.music && playing_now;
        let display_active = playing_now && settings.music_display != crate::settings::MusicDisplayStyle::Off;
        let title = if display_active && settings.music_display == crate::settings::MusicDisplayStyle::Title {
            music.playing_title()
        } else {
            String::new()
        };
        if title != last_title {
            leds.set_track_title(&title);
            last_title = title;
        }
        let Some(count) = settings.music_mode.cover_count().filter(|_| ring_active) else {
            if let Some(old) = pending.take() {
                old.abort();
                retry_at = Instant::now();
            }
            if !ring_active && !display_active {
                leds.set_music(None);
                continue;
            }
            let (r, g, b) = parse_hex(&settings.music_color);
            leds.set_music(Some(look(
                &settings,
                [[r, g, b]; 3],
                0,
                ring_active && settings.music_mode == MusicLedMode::Rgb,
            )));
            continue;
        };
        let playing = music.playing_cover();
        if let Some(key) = playing {
            let now = Instant::now();
            if last_cover.as_ref() != Some(&key) {
                if let Some(old) = pending.take() {
                    old.abort();
                }
                if let Some(last) = palette.take() {
                    previous = Some((last, now + Duration::from_secs(3)));
                }
                retry_at = now;
            }
            if pending.as_ref().is_some_and(|job| job.is_finished()) {
                palette = pending.take().unwrap().await.ok().flatten();
            }
            if pending.is_none() && palette.is_none() && now >= retry_at {
                retry_at = now + Duration::from_secs(15);
                let route = match key.source.as_str() {
                    "youtube" => proxy.route("youtube"),
                    "yandex-music" | "alice" => proxy.route("yandex"),
                    _ => Route::Direct,
                };
                pending = Some(tokio::spawn(player_palette(host.clone(), key.clone(), route)));
            }
            last_cover = Some(key);
            let visible = palette.as_deref().or_else(|| {
                previous.as_ref().filter(|(_, deadline)| now < *deadline).map(|(last, _)| last.as_slice())
            });
            let (colors, used) = expand(visible.unwrap_or_default(), count);
            leds.set_music(Some(look(&settings, colors, used, false)));
        } else {
            if let Some(old) = pending.take() {
                old.abort();
                retry_at = Instant::now();
            }
            leds.set_music(None);
        }
    }
}

async fn player_palette(host: Arc<Host>, playing: PlayingCover, route: Route) -> Option<Palette> {
    let snapshot = Music::player_cover(&host, &playing).await;
    if let Some(url) = snapshot.as_deref()
        && let Some(palette) = load_cover(&route, url).await
    {
        return Some(palette);
    }
    if snapshot.as_deref() == Some(playing.url.as_str()) {
        return None;
    }
    load_cover(&route, &playing.url).await
}

fn art_url(raw: &str) -> Option<reqwest::Url> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 8192 {
        return None;
    }
    let raw = raw.trim_start_matches("//").replace("%%", "400x400");
    let url = if raw.contains("://") {
        reqwest::Url::parse(&raw).ok()?
    } else {
        if raw.starts_with('/') || raw.contains(':') {
            return None;
        }
        reqwest::Url::parse(&format!("https://{raw}")).ok()?
    };
    safe_url(&url).then_some(url)
}

fn safe_url(url: &reqwest::Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") || url.port().is_some()
        || !url.username().is_empty() || url.password().is_some()
    {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_matches(['[', ']']).trim_end_matches('.');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return public_ip(ip);
    }
    host.contains('.') && ![".localhost", ".local", ".internal", ".home.arpa"].iter().any(|suffix| host.ends_with(suffix))
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            a != 0 && a < 224 && !(a == 100 && (64..=127).contains(&b))
                && !(a == 198 && (18..=19).contains(&b))
                && !(a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99)))
                && !ip.is_private() && !ip.is_loopback() && !ip.is_link_local() && !ip.is_documentation()
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a) && a != 0x2002
                && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
                && a != 0x3fff
        }
    }
}

struct PublicResolver;

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let addresses: Vec<_> = tokio::net::lookup_host((name.as_str(), 0)).await?
                .filter(|address| public_ip(address.ip())).collect();
            if addresses.is_empty() {
                return Err(io::Error::other("У обложки нет публичного адреса").into());
            }
            Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

async fn load_cover(route: &Route, raw: &str) -> Option<Palette> {
    if let Some(raw) = raw.strip_prefix("data:image/") {
        let (_, payload) = raw.split_once(";base64,")?;
        if payload.len() > MAX_BYTES.div_ceil(3) * 4 {
            return None;
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(payload).ok()?;
        return tokio::task::spawn_blocking(move || decode_palette(&bytes)).await.ok().flatten();
    }
    let url = art_url(raw)?;
    let mut client = reqwest::Client::builder()
        .user_agent(crate::net::user_agent())
        .no_proxy()
        .dns_resolver(Arc::new(PublicResolver))
        .redirect(reqwest::redirect::Policy::custom(|redirect| {
            if redirect.previous().len() < 3 && safe_url(redirect.url())
                && (redirect.url().scheme() == "https" || redirect.previous().iter().all(|url| url.scheme() == "http"))
            { redirect.follow() } else { redirect.stop() }
        }))
        .timeout(Duration::from_secs(7));
    match route {
        Route::Direct => {}
        Route::Blocked(_) => return None,
        Route::Tunnel(tunnel) => {
            let socks = reqwest::Proxy::all(format!("socks5://{}", tunnel.socks))
                .ok()?.basic_auth(&tunnel.user, &tunnel.pass);
            client = client.proxy(socks);
        }
    }
    let mut res = client.build().ok()?.get(url)
        .header(reqwest::header::ACCEPT, "image/webp,image/png,image/jpeg,image/*;q=0.8")
        .send().await.ok()?;
    if !res.status().is_success() || res.content_length().is_some_and(|len| len > MAX_BYTES as u64) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    tokio::task::spawn_blocking(move || decode_palette(&bytes)).await.ok().flatten()
}

fn decode_palette(bytes: &[u8]) -> Option<Palette> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2400);
    limits.max_image_height = Some(2400);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.thumbnail(48, 48).to_rgba8();
    cover_palette(image.pixels().map(|p| p.0))
}

/// Яркие оттенки обложки по убыванию заметности. Белое, серое и чёрное не берём вовсе:
/// подсветке нужны насыщенные контрастные цвета. Если цвета на обложке нет совсем
/// (только белое, чёрное и серое, а оттенки — лишь шум сжатия и сглаживание линий) — белый.
fn cover_palette(pixels: impl Iterator<Item = [u8; 4]>) -> Option<Palette> {
    const BINS: usize = 36;
    let mut bins = [(0.0f64, 0.0f64, 0.0f64); BINS];
    let mut opaque = 0usize;
    for [r, g, b, alpha] in pixels {
        if alpha < 32 {
            continue;
        }
        opaque += 1;
        let rgb = [r, g, b].map(|v| f64::from(v) / 255.0);
        let Some(hue) = hue_of(rgb) else { continue };
        let high = rgb[0].max(rgb[1]).max(rgb[2]);
        let chroma = high - rgb[0].min(rgb[1]).min(rgb[2]);
        let weight = chroma * chroma * f64::from(alpha) / 255.0;
        let bin = &mut bins[(hue / 10.0) as usize % BINS];
        bin.0 += weight * hue.to_radians().cos();
        bin.1 += weight * hue.to_radians().sin();
        bin.2 += weight;
    }
    let total: f64 = bins.iter().map(|b| b.2).sum();
    if opaque > 0 && total / (opaque as f64) < 0.008 {
        return Some(vec![WHITE]);
    }
    let mut order: Vec<usize> = (0..BINS).collect();
    order.sort_by(|&a, &b| bins[b].2.total_cmp(&bins[a].2));
    let colors: Palette = order.into_iter()
        .take_while(|&i| bins[i].2 > 0.0 && bins[i].2 >= total * 0.02)
        .take(8)
        .map(|i| vivid(bins[i].1.atan2(bins[i].0).to_degrees()))
        .collect();
    (!colors.is_empty()).then_some(colors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::led_midi::hue_gap;

    #[test]
    fn cover_colours_are_vivid_and_never_white_grey_or_black() {
        let pixels = std::iter::repeat_n([0, 0, 0, 255], 100)
            .chain(std::iter::repeat_n([255, 255, 255, 255], 200))
            .chain(std::iter::repeat_n([140, 40, 20, 255], 20));
        let palette = cover_palette(pixels).unwrap();
        assert_eq!(palette.len(), 1);
        let hue = hue_of(palette[0]).unwrap();
        assert!(hue < 20.0, "{hue}");
        assert!(palette[0].iter().cloned().fold(0.0, f64::max) > 0.95, "полная яркость: {:?}", palette[0]);
        assert_eq!(cover_palette([[255; 4], [0, 0, 0, 255], [128, 128, 128, 255]].into_iter()), Some(vec![WHITE]));
    }

    #[test]
    fn black_and_white_line_art_cover_is_white_not_red() {
        // белая бумага, чёрные линии и тёплые полутона сглаживания по краям линий
        let pixels = std::iter::repeat_n([250, 248, 244, 255], 1800)
            .chain(std::iter::repeat_n([20, 20, 22, 255], 300))
            .chain(std::iter::repeat_n([70, 52, 45, 255], 200))
            .chain(std::iter::repeat_n([120, 100, 90, 255], 100));
        let palette = cover_palette(pixels).unwrap();
        assert_eq!(palette, vec![WHITE]);
        assert_eq!(expand(&palette, 2), ([WHITE; 3], 1));
    }

    #[test]
    fn takes_top_cover_colours_without_synthesizing() {
        let pixels = std::iter::repeat_n([255, 0, 0, 255], 30)
            .chain(std::iter::repeat_n([255, 60, 0, 255], 25))
            .chain(std::iter::repeat_n([0, 80, 255, 255], 15));
        let palette = cover_palette(pixels).unwrap();

        let (one, used_one) = expand(&palette, 1);
        assert_eq!(used_one, 1);
        assert!(hue_of(one[0]).unwrap() < 10.0);

        // Похожие цвета (красный и оранжевый) берутся как есть, без отбрасывания.
        let (two, used_two) = expand(&palette, 2);
        assert_eq!(used_two, 2);
        let gap = hue_gap(hue_of(two[0]).unwrap(), hue_of(two[1]).unwrap());
        assert!(gap < 30.0, "ожидаются два самых заметных близких цвета: {gap}");

        let (three, used_three) = expand(&palette, 3);
        assert_eq!(used_three, 3);
        assert!(hue_gap(hue_of(three[2]).unwrap(), 220.0) < 25.0);

        // Однотонная обложка — никаких синтетических противоположных цветов/треугольников.
        let mono = vec![vivid(25.0)];
        for count in [1, 2, 3] {
            let (colors, used) = expand(&mono, count);
            assert_eq!(used, 1, "нельзя выдумывать цвета для однотонной обложки");
            for c in colors {
                assert!(hue_gap(hue_of(c).unwrap(), 25.0) < 2.0, "{colors:?}");
            }
        }

        // Два близких оттенка при запросе 3 — берёт ровно 2, третий не придумывает.
        let pair = vec![vivid(25.0), vivid(40.0)];
        let (actual, used_pair) = expand(&pair, 3);
        assert_eq!(used_pair, 2);
        assert!(hue_gap(hue_of(actual[0]).unwrap(), 25.0) < 2.0);
        assert!(hue_gap(hue_of(actual[1]).unwrap(), 40.0) < 2.0);
    }

    #[test]
    fn accepts_plugin_cdn_urls_and_rejects_local_targets() {
        assert!(art_url("https://avatars.yandex.net/get-music-content/123/400x400").is_some());
        assert!(art_url("https://i.ytimg.com/vi/abc/mqdefault.jpg").is_some());
        assert!(art_url("https://cdn.example.net/image.png").is_some());
        assert!(art_url("https://i.ytimg.com:8080/a").is_none());
        assert!(art_url("https://localhost/a").is_none());
        assert!(art_url("http://169.254.169.254/a").is_none());
        assert!(art_url("https://[::ffff:127.0.0.1]/a").is_none());
        assert!(art_url("https://speaker.local/a").is_none());
        assert_eq!(art_url("//avatars.mds.yandex.net/get-music-content/123/%%").unwrap().as_str(),
            "https://avatars.mds.yandex.net/get-music-content/123/400x400");
    }
}
