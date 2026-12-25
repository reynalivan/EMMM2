use crate::shared::errors::AppError;
use serde::{Deserialize, Serialize};

const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum IniEncoding {
    Utf8,
    ShiftJis,
    Gbk,
    Utf16Le,
    Utf16Be,
    Windows1252,
    LossyUtf8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum LineTerminator {
    None,
    Lf,
    CrLf,
    Cr,
}

pub struct DecodedIni {
    pub text: String,
    pub had_bom: bool,
    pub clean: bool,
    pub encoding: IniEncoding,
}

fn is_likely_utf16_le(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || !bytes.len().is_multiple_of(2) {
        return false;
    }
    let sample_pairs = (bytes.len() / 2).min(32);
    if sample_pairs < 2 {
        return false;
    }
    let mut odd_nuls = 0usize;
    let mut has_ascii_nul_pair = false;
    for pair in bytes.as_chunks::<2>().0.iter().take(sample_pairs) {
        if pair[1] == 0 {
            odd_nuls += 1;
            if pair[0].is_ascii() && pair[0] != 0 {
                has_ascii_nul_pair = true;
            }
        }
    }
    has_ascii_nul_pair && odd_nuls * 2 >= sample_pairs
}

fn is_likely_windows_1252(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    let mut ascii_text = 0usize;
    for &byte in bytes {
        if byte == 0x7F
            || (byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r'))
            || matches!(byte, 0x81 | 0x8D | 0x8F | 0x90 | 0x9D)
        {
            return false;
        }
        if byte.is_ascii_graphic() || matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
            ascii_text += 1;
        }
    }
    ascii_text > 0 && ascii_text * 2 > bytes.len()
}

pub fn decode_ini_source(bytes: &[u8]) -> DecodedIni {
    let utf8_bom = bytes.starts_with(&UTF8_BOM);
    let utf16_le_bom = bytes.starts_with(&[0xFF, 0xFE]);
    let utf16_be_bom = bytes.starts_with(&[0xFE, 0xFF]);

    if utf16_le_bom {
        let (decoded, _encoding, had_errors) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        if !had_errors {
            return DecodedIni {
                text: decoded.into_owned(),
                had_bom: true,
                clean: true,
                encoding: IniEncoding::Utf16Le,
            };
        }
        return DecodedIni {
            text: decoded.into_owned(),
            had_bom: true,
            clean: false,
            encoding: IniEncoding::LossyUtf8,
        };
    }

    if utf16_be_bom {
        let (decoded, _encoding, had_errors) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        if !had_errors {
            return DecodedIni {
                text: decoded.into_owned(),
                had_bom: true,
                clean: true,
                encoding: IniEncoding::Utf16Be,
            };
        }
        return DecodedIni {
            text: decoded.into_owned(),
            had_bom: true,
            clean: false,
            encoding: IniEncoding::LossyUtf8,
        };
    }

    let content = if utf8_bom {
        &bytes[UTF8_BOM.len()..]
    } else {
        bytes
    };

    if let Ok(text) = String::from_utf8(content.to_vec()) {
        return DecodedIni {
            text,
            had_bom: utf8_bom,
            clean: true,
            encoding: IniEncoding::Utf8,
        };
    }

    if !utf8_bom {
        if is_likely_utf16_le(content) {
            let (decoded, _encoding, had_errors) = encoding_rs::UTF_16LE.decode(content);
            if !had_errors {
                return DecodedIni {
                    text: decoded.into_owned(),
                    had_bom: false,
                    clean: true,
                    encoding: IniEncoding::Utf16Le,
                };
            }
        }

        let (decoded, _encoding, had_errors) = encoding_rs::SHIFT_JIS.decode(content);
        if !had_errors {
            return DecodedIni {
                text: decoded.into_owned(),
                had_bom: false,
                clean: true,
                encoding: IniEncoding::ShiftJis,
            };
        }

        let (decoded, _encoding, had_errors) = encoding_rs::GBK.decode(content);
        if !had_errors {
            return DecodedIni {
                text: decoded.into_owned(),
                had_bom: false,
                clean: true,
                encoding: IniEncoding::Gbk,
            };
        }

        if is_likely_windows_1252(content) {
            let (decoded, _encoding, had_errors) = encoding_rs::WINDOWS_1252.decode(content);
            if !had_errors {
                return DecodedIni {
                    text: decoded.into_owned(),
                    had_bom: false,
                    clean: true,
                    encoding: IniEncoding::Windows1252,
                };
            }
        }
    }

    DecodedIni {
        text: String::from_utf8_lossy(content).to_string(),
        had_bom: utf8_bom,
        clean: false,
        encoding: IniEncoding::LossyUtf8,
    }
}

pub fn decode_ini_bytes(bytes: &[u8]) -> (String, bool, bool) {
    let decoded = decode_ini_source(bytes);
    (decoded.text, decoded.had_bom, decoded.clean)
}

pub fn split_lines_preserving_terminators(text: &str) -> (Vec<String>, Vec<LineTerminator>) {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut terminators = Vec::new();
    let mut start = 0;
    let mut index = 0;

    while index < bytes.len() {
        let terminator = match bytes[index] {
            b'\n' => Some((LineTerminator::Lf, 1)),
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => Some((LineTerminator::CrLf, 2)),
            b'\r' => Some((LineTerminator::Cr, 1)),
            _ => None,
        };
        let Some((terminator, width)) = terminator else {
            index += 1;
            continue;
        };

        lines.push(text[start..index].to_string());
        terminators.push(terminator);
        index += width;
        start = index;
    }

    if start < text.len() {
        lines.push(text[start..].to_string());
        terminators.push(LineTerminator::None);
    }

    (lines, terminators)
}

pub fn render_lines(lines: &[String], terminators: &[LineTerminator]) -> Result<String, AppError> {
    if lines.len() != terminators.len() {
        return Err(AppError::Internal(
            "INI line/terminator metadata is inconsistent".to_string(),
        ));
    }

    let mut output = String::new();
    for (line, terminator) in lines.iter().zip(terminators) {
        output.push_str(line);
        output.push_str(match terminator {
            LineTerminator::None => "",
            LineTerminator::Lf => "\n",
            LineTerminator::CrLf => "\r\n",
            LineTerminator::Cr => "\r",
        });
    }
    Ok(output)
}

pub fn encode_ini_text(
    text: &str,
    encoding: IniEncoding,
    had_bom: bool,
) -> Result<Vec<u8>, AppError> {
    let mut output = match encoding {
        IniEncoding::Utf8 => text.as_bytes().to_vec(),
        IniEncoding::ShiftJis => {
            let (encoded, _encoding, had_errors) = encoding_rs::SHIFT_JIS.encode(text);
            if had_errors {
                return Err(AppError::Validation(
                    "Edited text contains characters that Shift-JIS cannot represent".to_string(),
                ));
            }
            encoded.into_owned()
        }
        IniEncoding::Gbk => {
            let (encoded, _encoding, had_errors) = encoding_rs::GBK.encode(text);
            if had_errors {
                return Err(AppError::Validation(
                    "Edited text contains characters that GBK cannot represent".to_string(),
                ));
            }
            encoded.into_owned()
        }
        IniEncoding::Utf16Le => {
            let (encoded, _encoding, had_errors) = encoding_rs::UTF_16LE.encode(text);
            if had_errors {
                return Err(AppError::Validation(
                    "Edited text contains characters that UTF-16LE cannot represent".to_string(),
                ));
            }
            encoded.into_owned()
        }
        IniEncoding::Utf16Be => {
            let mut bytes = Vec::with_capacity(text.len() * 2);
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }
            bytes
        }
        IniEncoding::Windows1252 => {
            let (encoded, _encoding, had_errors) = encoding_rs::WINDOWS_1252.encode(text);
            if had_errors {
                return Err(AppError::Validation(
                    "Edited text contains characters that Windows-1252 cannot represent"
                        .to_string(),
                ));
            }
            encoded.into_owned()
        }
        IniEncoding::LossyUtf8 => {
            return Err(AppError::Validation(
                "Cannot encode an INI decoded with data loss".to_string(),
            ));
        }
    };

    if had_bom {
        if encoding == IniEncoding::Utf16Le {
            let mut with_bom = vec![0xFF, 0xFE];
            with_bom.append(&mut output);
            return Ok(with_bom);
        } else if encoding == IniEncoding::Utf16Be {
            let mut with_bom = vec![0xFE, 0xFF];
            with_bom.append(&mut output);
            return Ok(with_bom);
        } else {
            let mut with_bom = UTF8_BOM.to_vec();
            with_bom.append(&mut output);
            return Ok(with_bom);
        }
    }
    Ok(output)
}

pub fn source_fingerprint(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
