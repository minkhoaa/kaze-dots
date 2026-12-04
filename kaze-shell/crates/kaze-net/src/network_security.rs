pub const PSK: u32 = 0x0100;
pub const ENTERPRISE: u32 = 0x0200;
pub const SAE: u32 = 0x0400;
pub const OWE: u32 = 0x0800;
pub const OWE_TRANSITION: u32 = 0x1000;
pub const SUITE_B_192: u32 = 0x2000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SecurityCapabilities {
    pub name: &'static str,
    pub enterprise: bool,
    pub sae: bool,
    pub owe: bool,
    pub suite_b: bool,
}

pub fn supports_sae(flags: u32) -> bool {
    flags & SAE != 0
}

pub fn supports_suite_b_192(flags: u32) -> bool {
    flags & SUITE_B_192 != 0
}

pub fn supports_owe(flags: u32) -> bool {
    let passworded = PSK | ENTERPRISE | SAE | SUITE_B_192;
    flags & passworded == 0 && flags & (OWE | OWE_TRANSITION) != 0
}

pub fn classify(flags: u32) -> SecurityCapabilities {
    let suite_b = supports_suite_b_192(flags);
    let enterprise = flags & ENTERPRISE != 0 || suite_b;
    let sae = supports_sae(flags);
    let owe = supports_owe(flags);
    let name = if suite_b {
        "wpa-eap-suite-b-192"
    } else if enterprise {
        "wpa-eap"
    } else if sae {
        "sae"
    } else if owe {
        "owe"
    } else {
        "wpa-psk"
    };
    SecurityCapabilities {
        name,
        enterprise,
        sae,
        owe,
        suite_b,
    }
}
