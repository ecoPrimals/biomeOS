//! BearDog-verified caller identities for broker authorization.

use zeroize::Zeroizing;

use crate::custody::CustodyAuthorization;
use crate::custody::{BearDogTransport, CustodyError, JsonRpcRequest, JsonRpcResponse};

/// A principal whose proof BearDog accepted.
///
/// Fields are private so remote adapters cannot turn caller-supplied strings
/// directly into authorization identities.
pub struct VerifiedPrincipal {
    name: String,
}

impl VerifiedPrincipal {
    pub(crate) fn as_str(&self) -> &str {
        &self.name
    }

    pub fn authorize(&self, proof: Zeroizing<Vec<u8>>) -> CustodyAuthorization {
        CustodyAuthorization {
            subject: self.name.clone(),
            proof,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(name: &str) -> Self {
        Self {
            name: name.to_owned(),
        }
    }
}

/// Verifies opaque caller evidence through BearDog before broker dispatch.
pub struct BearDogAuthenticator<T> {
    transport: T,
}

impl<T> BearDogAuthenticator<T> {
    pub const fn new(transport: T) -> Self {
        Self { transport }
    }
}

impl<T: BearDogTransport> BearDogAuthenticator<T> {
    pub async fn verify(
        &self,
        claimed_principal: String,
        proof: Zeroizing<Vec<u8>>,
    ) -> Result<VerifiedPrincipal, CustodyError> {
        if claimed_principal.is_empty() || claimed_principal.len() > 128 {
            return Err(CustodyError::Refused("principal"));
        }
        let response = self
            .transport
            .call(JsonRpcRequest {
                jsonrpc: "2.0".to_owned(),
                id: 0,
                method: "auth.verify_ionic".to_owned(),
                params: serde_json::json!({
                    "token": String::from_utf8_lossy(proof.as_slice()),
                    "method": "custody.provider_send",
                }),
            })
            .await?;
        verified_principal(response, claimed_principal)
    }
}

fn verified_principal(
    response: JsonRpcResponse,
    claimed_principal: String,
) -> Result<VerifiedPrincipal, CustodyError> {
    if let Some(error) = response.error {
        return Err(CustodyError::Protocol(error.message));
    }
    let result = response.result.ok_or(CustodyError::Refused("identity"))?;
    let verified = result.get("valid").and_then(serde_json::Value::as_bool) == Some(true)
        && result.get("scope_ok").and_then(serde_json::Value::as_bool) == Some(true)
        && result
            .pointer("/claims/sub")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|subject| subject == claimed_principal);
    if !verified {
        return Err(CustodyError::Refused("identity"));
    }
    Ok(VerifiedPrincipal {
        name: claimed_principal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custody::{CustodyFuture, JsonRpcError};

    struct Transport {
        verified: bool,
    }

    impl BearDogTransport for Transport {
        fn call(&self, request: JsonRpcRequest) -> CustodyFuture<'_, JsonRpcResponse> {
            let verified = self.verified && request.method == "auth.verify_ionic";
            Box::pin(async move {
                Ok(JsonRpcResponse {
                    jsonrpc: "2.0".to_owned(),
                    id: 1,
                    result: Some(serde_json::json!({
                        "valid": verified,
                        "scope_ok": verified,
                        "claims": {"sub": "gaia"},
                    })),
                    error: None::<JsonRpcError>,
                })
            })
        }
    }

    #[tokio::test]
    async fn only_bear_dog_verified_callers_become_principals() {
        let accepted = BearDogAuthenticator::new(Transport { verified: true })
            .verify("gaia".to_owned(), Zeroizing::new(b"opaque-proof".to_vec()))
            .await;
        assert!(accepted.is_ok());

        let refused = BearDogAuthenticator::new(Transport { verified: false })
            .verify("gaia".to_owned(), Zeroizing::new(b"bad-proof".to_vec()))
            .await;
        assert!(refused.is_err());
    }
}
