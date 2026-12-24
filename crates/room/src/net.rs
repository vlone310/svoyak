use std::net::{IpAddr, Ipv4Addr};

use qrcode::{EcLevel, QrCode, render::svg};

/// Адреса этого компьютера в локальной сети, самый вероятный первым.
///
/// VPN и виртуальные машины заводят свои адреса, до которых телефон не
/// достучится; они уходят в конец списка.
pub fn lan_addresses() -> Vec<Ipv4Addr> {
    let mut found: Vec<(bool, bool, String, Ipv4Addr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() => {
                Some((is_virtual(&i.name), !ip.is_private(), i.name, ip))
            }
            _ => None,
        })
        .collect();
    found.sort();
    found.into_iter().map(|(.., ip)| ip).collect()
}

fn is_virtual(interface: &str) -> bool {
    [
        "utun",
        "tun",
        "tap",
        "wg",
        "ppp",
        "bridge",
        "br-",
        "docker",
        "veth",
        "vmnet",
        "virbr",
        "vEthernet",
    ]
    .iter()
    .any(|prefix| interface.starts_with(prefix))
}

/// QR-код для показа на табло; `None`, если текст не помещается в код.
pub fn qr_svg(text: &str) -> Option<String> {
    let code = QrCode::with_error_correction_level(text, EcLevel::M).ok()?;
    Some(code.render::<svg::Color>().min_dimensions(320, 320).build())
}

/// QR-код для терминала: светлые модули рисуются блоками, как на тёмном фоне.
pub fn qr_text(text: &str) -> Option<String> {
    let code = QrCode::with_error_correction_level(text, EcLevel::L).ok()?;
    let width = code.width() as i32;
    let colors = code.to_colors();
    let light = |x: i32, y: i32| {
        let inside = (0..width).contains(&x) && (0..width).contains(&y);
        !inside || colors[(y * width + x) as usize] == qrcode::Color::Light
    };
    let mut out = String::new();
    for y in (-2..width + 2).step_by(2) {
        for x in -2..width + 2 {
            out.push(match (light(x, y), light(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push('\n');
    }
    Some(out)
}
