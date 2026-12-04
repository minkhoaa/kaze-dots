bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct SecurityFlags: u32 {
        const PSK = 0x0100;
        const EAP = 0x0200;
        const SAE = 0x0400;
        const OWE = 0x0800;
        const OWE_TRANSITION = 0x1000;
        const SUITE_B_192 = 0x2000;
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum KeyManagement {
    #[default]
    Psk,
    Sae,
    Owe,
    Enterprise,
    EnterpriseSuiteB,
}

impl KeyManagement {
    pub fn from_rsn(flags: u32) -> Self {
        let flags = SecurityFlags::from_bits_truncate(flags);
        if flags.contains(SecurityFlags::SUITE_B_192) {
            Self::EnterpriseSuiteB
        } else if flags.contains(SecurityFlags::EAP) {
            Self::Enterprise
        } else if flags.contains(SecurityFlags::SAE) {
            Self::Sae
        } else if !flags.contains(SecurityFlags::PSK)
            && flags.intersects(SecurityFlags::OWE | SecurityFlags::OWE_TRANSITION)
        {
            Self::Owe
        } else {
            Self::Psk
        }
    }

    pub fn nm_name(self) -> &'static str {
        match self {
            Self::Psk => "wpa-psk",
            Self::Sae => "sae",
            Self::Owe => "owe",
            Self::Enterprise => "wpa-eap",
            Self::EnterpriseSuiteB => "wpa-eap-suite-b-192",
        }
    }

    pub fn enterprise(self) -> bool {
        matches!(self, Self::Enterprise | Self::EnterpriseSuiteB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn security_precedence_preserves_password_requirements() {
        for (flags, expected) in [
            (SecurityFlags::OWE_TRANSITION, KeyManagement::Owe),
            (
                SecurityFlags::OWE_TRANSITION | SecurityFlags::PSK,
                KeyManagement::Psk,
            ),
            (SecurityFlags::SAE | SecurityFlags::PSK, KeyManagement::Sae),
            (
                SecurityFlags::SAE | SecurityFlags::EAP,
                KeyManagement::Enterprise,
            ),
            (
                SecurityFlags::SUITE_B_192 | SecurityFlags::EAP,
                KeyManagement::EnterpriseSuiteB,
            ),
        ] {
            assert_eq!(KeyManagement::from_rsn(flags.bits()), expected);
        }
    }
}
