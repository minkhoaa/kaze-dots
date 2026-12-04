use super::{network_manager_security::KeyManagement, owned};
use crate::Properties;
use kaze_security::SecureBuffer;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EapMethod {
    #[default]
    Peap,
    Ttls,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Phase2Auth {
    #[default]
    MsChapV2,
    Pap,
    MsChap,
    Chap,
}

pub struct EnterpriseCredentials {
    pub eap: EapMethod,
    pub phase2: Phase2Auth,
    pub identity: String,
    pub anonymous_identity: String,
    pub password: SecureBuffer,
    pub ca_certificate: String,
    pub domain_suffix: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Validation {
    #[error("Missing enterprise identity")]
    MissingIdentity,
    #[error("Missing or invalid enterprise password")]
    MissingPassword,
    #[error("Unsupported EAP inner authentication")]
    UnsupportedPhase2,
    #[error("CA certificate path must be absolute")]
    CaCertificateNotAbsolute,
    #[error("This network requires certificate-based authentication")]
    CertificateRequired,
}

impl EnterpriseCredentials {
    pub fn validate(&self, management: KeyManagement) -> Result<&str, Validation> {
        if management != KeyManagement::Enterprise {
            return Err(Validation::CertificateRequired);
        }
        if self.identity.is_empty() {
            return Err(Validation::MissingIdentity);
        }
        let password = std::str::from_utf8(self.password.bytes())
            .ok()
            .filter(|value| !value.is_empty() && !value.contains('\0'))
            .ok_or(Validation::MissingPassword)?;
        if self.eap == EapMethod::Peap && self.phase2 != Phase2Auth::MsChapV2 {
            return Err(Validation::UnsupportedPhase2);
        }
        if !self.ca_certificate.is_empty()
            && (!Path::new(&self.ca_certificate).is_absolute()
                || self.ca_certificate.contains('\0'))
        {
            return Err(Validation::CaCertificateNotAbsolute);
        }
        Ok(password)
    }

    pub fn settings(&self, management: KeyManagement) -> zbus::Result<Properties> {
        let password = self
            .validate(management)
            .map_err(|error| zbus::Error::Failure(error.to_string()))?;
        let eap = match self.eap {
            EapMethod::Peap => "peap",
            EapMethod::Ttls => "ttls",
        };
        let phase2 = match self.phase2 {
            Phase2Auth::MsChapV2 => "mschapv2",
            Phase2Auth::Pap => "pap",
            Phase2Auth::MsChap => "mschap",
            Phase2Auth::Chap => "chap",
        };
        let mut settings = Properties::from([
            ("eap".into(), owned(vec![eap])?),
            ("phase2-auth".into(), owned(phase2)?),
            ("identity".into(), owned(self.identity.clone())?),
            ("password".into(), owned(password.to_owned())?),
        ]);
        if !self.anonymous_identity.is_empty() {
            settings.insert(
                "anonymous-identity".into(),
                owned(self.anonymous_identity.clone())?,
            );
        }
        if !self.domain_suffix.is_empty() {
            settings.insert(
                "domain-suffix-match".into(),
                owned(self.domain_suffix.clone())?,
            );
        }
        if self.ca_certificate.is_empty() {
            settings.insert("system-ca-certs".into(), true.into());
        } else {
            settings.insert(
                "ca-cert".into(),
                owned(format!("file://{}\0", self.ca_certificate).into_bytes())?,
            );
        }
        Ok(settings)
    }
}
