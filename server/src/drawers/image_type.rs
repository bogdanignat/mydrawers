use super::model::ImageType;

/// The type of an image, only from its first bytes: its name and what the browser says about it can
/// be anything. SVG is not one of them, because it can have scripts.
pub fn detect(content: &[u8]) -> Option<ImageType> {
    match content {
        [0xFF, 0xD8, 0xFF, ..] => Some(ImageType::Jpeg),
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', ..] => Some(ImageType::Png),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(ImageType::Gif),
        // Between them is the size.
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some(ImageType::Webp),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_bytes_decide() {
        let cases: [(&[u8], Option<ImageType>); 15] = [
            (b"\xFF\xD8\xFF\xE0", Some(ImageType::Jpeg)),
            (b"\x89PNG\r\n\x1A\n", Some(ImageType::Png)),
            (b"GIF87a", Some(ImageType::Gif)),
            (b"GIF89a", Some(ImageType::Gif)),
            (b"RIFF\x24\0\0\0WEBPVP8 ", Some(ImageType::Webp)),
            (b"", None),
            (b"\xFF\xD8", None),
            (b"\x89PNG", None),
            (b"GIF88a", None),
            (b"RIFF\x24\0\0\0WEB", None),
            (b"RIFF\x24\0\0\0WAVE", None),
            (b" \x89PNG\r\n\x1A\n", None),
            (b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", None),
            (b"<!doctype html><script>alert(1)</script>", None),
            (b"%PDF-1.7", None),
        ];
        for (content, expected) in cases {
            assert_eq!(detect(content), expected, "{content:?}");
        }
    }
}
