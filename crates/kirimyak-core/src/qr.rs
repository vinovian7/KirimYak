use qrcode::{render::svg, QrCode};

use crate::error::KirimYakError;

/// Generates a clean inline SVG QR code for the given session URL.
pub fn generate_qr_svg(url: &str) -> Result<String, KirimYakError> {
    let code = QrCode::new(url.as_bytes())
        .map_err(|e| KirimYakError::Internal(format!("QR generation error: {e}")))?;

    let svg_markup = code
        .render::<svg::Color>()
        .min_dimensions(240, 240)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();

    Ok(svg_markup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_svg_qr_code() {
        let svg = generate_qr_svg("https://192.168.1.5:8443/?token=abc123").unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.contains("</svg>"));
    }
}
