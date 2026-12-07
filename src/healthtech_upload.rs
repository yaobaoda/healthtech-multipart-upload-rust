use std::env;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadError {
    MissingApiKey,
    InvalidAppointment,
    InvalidMedia,
    Transport(String),
    Api { code: String, message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppointmentMedia {
    pub appointment_id: String,
    pub object_key: String,
    pub content_type: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadPlan {
    pub upload_id: String,
    pub part_numbers: Vec<u32>,
    pub notification: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub path: String,
    pub body: String,
}

pub struct InfraiClient {
    api_key: String,
    http: reqwest::blocking::Client,
    live: bool,
    pub requests: Vec<HttpRequest>,
}

impl InfraiClient {
    pub fn from_env() -> Result<Self, UploadError> {
        let api_key = env::var("INFRAI_API_KEY").map_err(|_| UploadError::MissingApiKey)?;
        Ok(Self {
            api_key,
            http: reqwest::blocking::Client::new(),
            live: true,
            requests: Vec::new(),
        })
    }

    fn request(&mut self, method: &str, path: String, body: String) -> Result<String, UploadError> {
        if self.api_key.is_empty() {
            return Err(UploadError::MissingApiKey);
        }
        self.requests.push(HttpRequest {
            method: method.to_owned(),
            path: path.clone(),
            body: body.clone(),
        });
        if !self.live {
            return Ok(
                "{\"ok\":true,\"data\":{\"upload_id\":\"demo-upload\"},\"metadata\":{}}".to_owned(),
            );
        }
        let response = self
            .http
            .request(
                method
                    .parse()
                    .map_err(|e| UploadError::Transport(format!("invalid method: {e}")))?,
                format!("https://api.infrai.cc{path}"),
            )
            .bearer_auth(&self.api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .map_err(|e| UploadError::Transport(e.to_string()))?;
        let status = response.status();
        let text = response
            .text()
            .map_err(|e| UploadError::Transport(e.to_string()))?;
        if !status.is_success() {
            return Err(UploadError::Api {
                code: status.to_string(),
                message: text,
            });
        }
        Ok(text)
    }

    pub async fn create_bucket(&mut self, bucket: &str) -> Result<(), UploadError> {
        let envelope = self.request(
            "POST",
            "/v1/storage/bucket/create".to_owned(),
            format!("{{\"name\":\"{bucket}\"}}"),
        )?;
        decode_ok(&envelope).map(|_| ())
    }

    pub async fn create_upload(
        &mut self,
        bucket: &str,
        media: &AppointmentMedia,
    ) -> Result<String, UploadError> {
        let _capability_marker = "infrai.storage.multipart.create";
        let path = format!("/v1/storage/multipart/create/{bucket}");
        let body = format!(
            "{{\"key\":\"{}\",\"content_type\":\"{}\",\"idempotency_key\":\"appointment-{}\"}}",
            media.object_key, media.content_type, media.appointment_id
        );
        let envelope = self.request("POST", path, body)?;
        let _ = decode_ok(&envelope)?;
        let value: serde_json::Value =
            serde_json::from_str(&envelope).map_err(|e| UploadError::Api {
                code: "invalid_response".to_owned(),
                message: e.to_string(),
            })?;
        value["data"]["upload_id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| UploadError::Api {
                code: "invalid_response".to_owned(),
                message: "missing data.upload_id".to_owned(),
            })
    }

    pub async fn presign_part(
        &mut self,
        upload_id: &str,
        part_number: u32,
    ) -> Result<(), UploadError> {
        let path = format!("/v1/storage/multipart/presign_part/{upload_id}/{part_number}");
        let body = format!("{{\"upload_id\":\"{upload_id}\",\"part_number\":{part_number},\"idempotency_key\":\"{upload_id}-{part_number}\"}}");
        let envelope = self.request("POST", path, body)?;
        decode_ok(&envelope).map(|_| ())
    }

    pub async fn complete_upload(
        &mut self,
        upload_id: &str,
        parts: &[u32],
    ) -> Result<(), UploadError> {
        let values = parts
            .iter()
            .map(|part| part.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let body = format!("{{\"parts\":[{values}],\"idempotency_key\":\"{upload_id}-complete\"}}");
        let envelope = self.request(
            "POST",
            format!("/v1/storage/multipart/complete/{upload_id}"),
            body,
        )?;
        decode_ok(&envelope).map(|_| ())
    }

    pub fn delete_bucket(&mut self, bucket: &str) -> Result<(), UploadError> {
        let envelope = self.request(
            "DELETE",
            format!("/v1/storage/bucket/delete/{bucket}"),
            "{}".to_owned(),
        )?;
        decode_ok(&envelope).map(|_| ())
    }
}

fn decode_ok(envelope: &str) -> Result<&str, UploadError> {
    if envelope.contains("\"ok\":true") {
        Ok(envelope)
    } else {
        Err(UploadError::Api {
            code: "api_rejected".to_owned(),
            message: envelope.to_owned(),
        })
    }
}

pub async fn prepare_media_upload(
    client: &mut InfraiClient,
    bucket: &str,
    media: AppointmentMedia,
) -> Result<UploadPlan, UploadError> {
    if media.appointment_id.trim().is_empty() {
        return Err(UploadError::InvalidAppointment);
    }
    if media.bytes == 0 || media.content_type.trim().is_empty() {
        return Err(UploadError::InvalidMedia);
    }
    client.create_bucket(bucket).await?;
    let upload_id = client.create_upload(bucket, &media).await?;
    let part_count = ((media.bytes + 5_242_879) / 5_242_880) as u32;
    let parts = (1..=part_count).collect::<Vec<_>>();
    for part in &parts {
        client.presign_part(&upload_id, *part).await?;
    }
    client.complete_upload(&upload_id, &parts).await?;
    Ok(UploadPlan {
        upload_id,
        part_numbers: parts,
        notification: format!(
            "Appointment {} media is ready for clinical review",
            media.appointment_id
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(bytes: u64) -> AppointmentMedia {
        AppointmentMedia {
            appointment_id: "apt-204".to_owned(),
            object_key: "appointments/apt-204/scan.dcm".to_owned(),
            content_type: "application/dicom".to_owned(),
            bytes,
        }
    }

    #[test]
    fn two_parts_produce_one_completion_and_a_safe_notification() {
        let mut client = InfraiClient {
            api_key: "test-key".to_owned(),
            http: reqwest::blocking::Client::new(),
            live: false,
            requests: Vec::new(),
        };
        let plan = crate::block_on(prepare_media_upload(
            &mut client,
            "health-media",
            media(5_242_881),
        ))
        .unwrap();
        assert_eq!(plan.part_numbers, vec![1, 2]);
        assert_eq!(
            plan.notification,
            "Appointment apt-204 media is ready for clinical review"
        );
        assert_eq!(
            client.requests.last().unwrap().path,
            "/v1/storage/multipart/complete/demo-upload"
        );
    }
}
