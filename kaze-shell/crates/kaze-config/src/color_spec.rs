use std::{fmt, str::FromStr};

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use crate::toml_util::config_enum;

config_enum! {
    ColorRole {
        Primary => "primary",
        OnPrimary => "on_primary",
        PrimaryContainer => "primary_container",
        OnPrimaryContainer => "on_primary_container",
        Secondary => "secondary",
        OnSecondary => "on_secondary",
        SecondaryContainer => "secondary_container",
        OnSecondaryContainer => "on_secondary_container",
        Tertiary => "tertiary",
        OnTertiary => "on_tertiary",
        TertiaryContainer => "tertiary_container",
        OnTertiaryContainer => "on_tertiary_container",
        Error => "error",
        OnError => "on_error",
        ErrorContainer => "error_container",
        OnErrorContainer => "on_error_container",
        Surface => "surface",
        OnSurface => "on_surface",
        OnSurfaceVariant => "on_surface_variant",
        SurfaceContainerLow => "surface_container_low",
        SurfaceContainer => "surface_container",
        SurfaceContainerHigh => "surface_container_high",
        SurfaceContainerHighest => "surface_container_highest",
        OutlineVariant => "outline_variant",
        Shadow => "shadow",
        Scrim => "scrim",
        Hover => "hover",
        OnHover => "on_hover",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorSpec {
    Role(ColorRole),
    Fixed([u8; 4]),
}

impl Default for ColorSpec {
    fn default() -> Self {
        Self::Fixed([0; 4])
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid color value {0:?} (expected a color role token or hex color)")]
pub struct InvalidColorSpec(String);

impl FromStr for ColorSpec {
    type Err = InvalidColorSpec;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let value = raw.trim();
        if let Some(bytes) = parse_hex(value.strip_prefix('#').unwrap_or(value)) {
            return Ok(Self::Fixed(bytes));
        }
        ColorRole::VALUES
            .iter()
            .copied()
            .find(|role| role.as_str().eq_ignore_ascii_case(value))
            .map(Self::Role)
            .ok_or_else(|| InvalidColorSpec(raw.to_owned()))
    }
}

fn parse_hex(text: &str) -> Option<[u8; 4]> {
    let digits_per_channel = match text.len() {
        3 | 4 => 1,
        6 | 8 => 2,
        _ => return None,
    };
    let mut rgba = [255; 4];
    for (channel, digits) in rgba
        .iter_mut()
        .zip(text.as_bytes().chunks_exact(digits_per_channel))
    {
        let high = char::from(digits[0]).to_digit(16)? as u8;
        *channel = if digits_per_channel == 1 {
            high * 17
        } else {
            (high << 4) | char::from(digits[1]).to_digit(16)? as u8
        };
    }
    Some(rgba)
}

impl fmt::Display for ColorSpec {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Role(role) => out.write_str(role.as_str()),
            Self::Fixed([red, green, blue, alpha]) => {
                write!(out, "#{red:02X}{green:02X}{blue:02X}")?;
                if alpha != 255 {
                    write!(out, "{alpha:02X}")?;
                }
                Ok(())
            }
        }
    }
}

impl Serialize for ColorSpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Role(role) => serializer.serialize_str(role.as_str()),
            Self::Fixed(_) => serializer.collect_str(self),
        }
    }
}

impl<'de> Deserialize<'de> for ColorSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ColorVisitor;

        impl de::Visitor<'_> for ColorVisitor {
            type Value = ColorSpec;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a color role token or hex color")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<ColorSpec, E> {
                value.parse().map_err(E::custom)
            }
        }

        deserializer.deserialize_str(ColorVisitor)
    }
}

pub fn color_spec_from_config_string(raw: &str) -> Result<ColorSpec, InvalidColorSpec> {
    raw.parse()
}

pub fn color_spec_to_config_string(spec: &ColorSpec) -> String {
    spec.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_colors_canonicalize_roles_and_hex() -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Deserialize, Serialize)]
        struct Colors {
            role: ColorSpec,
            opaque: ColorSpec,
            transparent: ColorSpec,
        }

        let colors: Colors =
            toml::from_str("role = '  On_Primary '\nopaque = 'abC'\ntransparent = '#abc8'\n")?;
        assert_eq!(colors.role, ColorSpec::Role(ColorRole::OnPrimary));
        let table: toml::Table = toml::to_string(&colors)?.parse()?;
        assert_eq!(table["role"].as_str(), Some("on_primary"));
        assert_eq!(table["opaque"].as_str(), Some("#AABBCC"));
        assert_eq!(table["transparent"].as_str(), Some("#AABBCC88"));
        assert!("#aa0z".parse::<ColorSpec>().is_err());
        Ok(())
    }
}
