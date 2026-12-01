//! Capturas de tela prontas para o modelo: reduzidas, em PNG.
//!
//! O tamanho final respeita o que os modelos de visão aproveitam (lado maior
//! até 1568 px e cerca de 1,15 megapixel): acima disso a API reduz de
//! qualquer jeito e a imagem só custa mais tokens. A redução é por média de
//! área, que preserva texto pequeno melhor que pegar um pixel a cada N.

use std::io::Cursor;

use crate::DesktopError;

/// Lado maior da imagem enviada ao modelo.
pub const MAX_SIDE: u32 = 1568;
/// Área máxima da imagem enviada ao modelo.
pub const MAX_PIXELS: u64 = 1_150_000;

/// Captura codificada em PNG, com o tamanho original para converter
/// coordenadas da imagem em coordenadas reais.
#[derive(Clone, PartialEq, Eq)]
pub struct Screenshot {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
}

impl std::fmt::Debug for Screenshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screenshot")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("source_width", &self.source_width)
            .field("source_height", &self.source_height)
            .field("png_bytes", &self.png.len())
            .finish()
    }
}

impl Screenshot {
    /// Pixels reais por pixel da imagem (1.0 quando não foi reduzida).
    pub fn scale(&self) -> f64 {
        if self.width == 0 {
            1.0
        } else {
            f64::from(self.source_width) / f64::from(self.width)
        }
    }
}

/// Ordem dos canais na entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelLayout {
    /// 4 bytes por pixel, B G R A (GDI do Windows).
    Bgra,
    /// 4 bytes por pixel, R G B A.
    Rgba,
    /// 3 bytes por pixel, R G B.
    Rgb,
}

impl PixelLayout {
    fn bytes(self) -> usize {
        match self {
            Self::Bgra | Self::Rgba => 4,
            Self::Rgb => 3,
        }
    }
}

/// Tamanho final: cabe em `MAX_SIDE` e `MAX_PIXELS`, mantém a proporção e
/// nunca aumenta.
pub fn fit(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (width, height);
    }
    let (w, h) = (f64::from(width), f64::from(height));
    let by_side = f64::from(MAX_SIDE) / w.max(h);
    let by_area = (MAX_PIXELS as f64 / (w * h)).sqrt();
    let factor = by_side.min(by_area).min(1.0);
    if factor >= 1.0 {
        return (width, height);
    }
    // A folga evita perder um pixel por arredondamento (1567,999…).
    let scaled = |v: f64| ((v * factor + 1e-6).floor() as u32).max(1);
    (scaled(w), scaled(h))
}

/// Pixels crus → `Screenshot` (reduzida se preciso, sem canal alfa).
pub fn encode(
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
) -> Result<Screenshot, DesktopError> {
    let expected = width as usize * height as usize * layout.bytes();
    if width == 0 || height == 0 || pixels.len() < expected {
        return Err(DesktopError::Failed(format!(
            "captura inválida: {width}x{height} com {} bytes",
            pixels.len()
        )));
    }
    let rgb = to_rgb(&pixels[..expected], layout);
    let (out_w, out_h) = fit(width, height);
    let rgb = if (out_w, out_h) == (width, height) {
        rgb
    } else {
        downscale(&rgb, width, height, out_w, out_h)
    };
    Ok(Screenshot {
        png: png_rgb(&rgb, out_w, out_h)?,
        width: out_w,
        height: out_h,
        source_width: width,
        source_height: height,
    })
}

/// PNG de qualquer ferramenta do sistema → `Screenshot` reduzida.
pub fn from_png(bytes: &[u8]) -> Result<Screenshot, DesktopError> {
    let bad = |e: png::DecodingError| DesktopError::Failed(format!("PNG da captura inválido: {e}"));
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // 8 bits por canal, paleta expandida: sobram só cinza, cinza+alfa, RGB e RGBA.
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(bad)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| DesktopError::Failed(String::from("captura grande demais")))?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(bad)?;
    buf.truncate(info.buffer_size());
    let (width, height) = (info.width, info.height);
    let rgb: Vec<u8> = match info.color_type {
        png::ColorType::Rgb => buf,
        png::ColorType::Rgba => to_rgb(&buf, PixelLayout::Rgba),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g]).collect(),
        png::ColorType::GrayscaleAlpha => buf
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0]])
            .collect(),
        png::ColorType::Indexed => {
            return Err(DesktopError::Failed(String::from(
                "PNG com paleta não expandida",
            )));
        }
    };
    encode(width, height, &rgb, PixelLayout::Rgb)
}

fn to_rgb(pixels: &[u8], layout: PixelLayout) -> Vec<u8> {
    match layout {
        PixelLayout::Rgb => pixels.to_vec(),
        PixelLayout::Rgba => pixels
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
        PixelLayout::Bgra => pixels
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect(),
    }
}

/// Redução por média de área (cada pixel de saída é a média do retângulo de
/// origem que ele cobre).
fn downscale(rgb: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let mut out = Vec::with_capacity(dw * dh * 3);
    for y in 0..dh {
        let y0 = y * sh / dh;
        let y1 = ((y + 1) * sh / dh).max(y0 + 1);
        for x in 0..dw {
            let x0 = x * sw / dw;
            let x1 = ((x + 1) * sw / dw).max(x0 + 1);
            let mut sum = [0u64; 3];
            for row in y0..y1 {
                let line = &rgb[(row * sw + x0) * 3..(row * sw + x1) * 3];
                for p in line.chunks_exact(3) {
                    sum[0] += u64::from(p[0]);
                    sum[1] += u64::from(p[1]);
                    sum[2] += u64::from(p[2]);
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            out.extend(sum.map(|c| ((c + n / 2) / n) as u8));
        }
    }
    out
}

fn png_rgb(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, DesktopError> {
    let bad = |e: png::EncodingError| DesktopError::Failed(format!("gerar PNG: {e}"));
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        // Capturas de tela comprimem bem; o modo rápido já basta.
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(bad)?;
        writer.write_image_data(rgb).map_err(bad)?;
        writer.finish().map_err(bad)?;
    }
    Ok(out)
}

/// Base64 padrão (RFC 4648, com `=`), para mandar a imagem ao modelo.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let symbols = chunk.len() + 1;
        for i in 0..4 {
            if i < symbols {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tamanho_cabe_no_limite_e_nao_aumenta() {
        assert_eq!(fit(800, 600), (800, 600));
        let (w, h) = fit(3840, 2160);
        assert!(w <= MAX_SIDE && h <= MAX_SIDE);
        assert!(u64::from(w) * u64::from(h) <= MAX_PIXELS);
        // Proporção mantida (16:9).
        assert!((f64::from(w) / f64::from(h) - 16.0 / 9.0).abs() < 0.01);
        // Faixa muito larga: limitada pelo lado.
        assert_eq!(fit(6000, 300).0, MAX_SIDE);
    }

    #[test]
    fn bgra_vira_png_reduzido_e_legivel() {
        let (w, h) = (2560u32, 1440u32);
        // Metade esquerda azul, metade direita vermelha (em BGRA).
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..h {
            for x in 0..w {
                bgra.extend(if x < w / 2 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                });
            }
        }
        let shot = encode(w, h, &bgra, PixelLayout::Bgra).unwrap();
        assert_eq!((shot.source_width, shot.source_height), (w, h));
        assert!(shot.width < w && shot.scale() > 1.0);

        // Lê de volta: as cores certas, nos lugares certos.
        let mut reader = png::Decoder::new(Cursor::new(&shot.png))
            .read_info()
            .unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (shot.width, shot.height));
        assert_eq!(&buf[..3], &[0, 0, 255]); // canto esquerdo: azul
        let last = (shot.width as usize - 1) * 3;
        assert_eq!(&buf[last..last + 3], &[255, 0, 0]); // canto direito: vermelho

        // E o PNG reprocessado não reduz de novo.
        let again = from_png(&shot.png).unwrap();
        assert_eq!((again.width, again.height), (shot.width, shot.height));
    }

    #[test]
    fn media_de_area_preserva_cinza() {
        // Xadrez preto e branco 4x4 → 2x2 cinza.
        let mut rgb = Vec::new();
        for y in 0..4 {
            for x in 0..4 {
                let v = if (x + y) % 2 == 0 { 0 } else { 255 };
                rgb.extend([v, v, v]);
            }
        }
        let out = downscale(&rgb, 4, 4, 2, 2);
        assert!(out.iter().all(|&c| c == 128));
    }

    #[test]
    fn entrada_curta_e_recusada() {
        assert!(encode(10, 10, &[0; 12], PixelLayout::Rgb).is_err());
        assert!(encode(0, 10, &[], PixelLayout::Rgb).is_err());
        assert!(from_png(b"nao e png").is_err());
    }

    #[test]
    fn base64_padrao() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
    }
}
