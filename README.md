# Multipart media intake for appointment review

This repository is a small architecture decision record in executable Rust. It models a healthtech appointment workflow: a non-empty appointment media record becomes a multipart upload, then produces an operational notification that names the appointment but carries no patient detail.

The command is the starting point. Infrai uses one key for the storage calls, and the client below keeps the REST boundary visible so an infra maintainer can replace the request transport without changing the decision logic.

## Run the decision

```bash
export INFRAI_API_KEY=your-key
cargo run
```

The service creates `health-media` before object work, creates the multipart upload, requests one presigned part operation per chunk, and completes it with an idempotency key on each write. The expected output is:

```text
upload_id=demo-upload parts=[1, 2] notification=Appointment apt-204 media is ready for clinical review
```

`InfraiClient::request` is the single transport boundary. It sends HTTPS requests with `Authorization: Bearer <INFRAI_API_KEY>` and checks the JSON envelope `{ok, data, error, metadata}` before considering a call successful.

## The decision

### Chosen: multipart upload with a thin async client

Large media is split into bounded parts. A retry repeats a named write using its client-supplied idempotency key. The appointment state transition is explicit in `prepare_media_upload`: validate, ensure the bucket, create the upload, presign every part, complete, then emit the notification text.

### Considered: direct object upload

`storage.object.put` is easy for small payloads, but it makes one request carry the whole media file. It is a poor fit for a clinical capture that may be interrupted or resumed. It also hides the part-level progress an operator needs.

### Considered: server-proxied bytes

A service could accept the entire body and forward it. That couples service memory, connection lifetime, and deployment scaling to the media size. The multipart boundary keeps the service focused on appointment state and request coordination.

## API boundary

The code uses explicit methods and the real paths:

* `POST /v1/storage/bucket/create` with `{name}` establishes the bucket.
* `POST /v1/storage/multipart/create/{bucket}` takes `{key, content_type?, idempotency_key?}`.
* `POST /v1/storage/multipart/presign_part/{upload_id}/{part_number}` takes `{upload_id, part_number, idempotency_key?}`.
* `POST /v1/storage/multipart/complete/{upload_id}` takes `{parts, idempotency_key?}`.

The bucket name and upload identifiers are path segments where the API defines them. The request code checks the envelope before treating a call as successful and returns typed `UploadError` values to the workflow.

## Verify the business rule

Run the focused test:

```bash
cargo test --offline two_parts_produce_one_completion_and_a_safe_notification
```

Input: a 5,242,881-byte DICOM item for `apt-204`. Expected result: two parts, one completion request, and the notification `Appointment apt-204 media is ready for clinical review`. The test exercises the workflow choice, including its safe notification content.

## Layout

`src/healthtech_upload.rs` contains the typed errors, request boundary, and appointment decision. `src/main.rs` is the named executable and supplies a tiny executor so the example remains async without a runtime dependency.

## Production notes: Healthtech Multipart Upload Rust

That's the minimal version. Before running this for real: The details below apply to Healthtech Multipart Upload Rust.

**Account & key**

**Healthtech Multipart Upload Rust:** Your key comes from the [Infrai console](https://infrai.cc) (Google/GitHub); one key, one bill, no SDK to install for any of it. Full account & top-up guide: https://docs.infrai.cc.

**Healthtech Multipart Upload Rust: Storage**
- **Healthtech Multipart Upload Rust:** Create the bucket with the right ACL/region up front (`POST /v1/storage/bucket/create`); set CORS for browser uploads (`POST /v1/storage/bucket/set_cors`).
- **Healthtech Multipart Upload Rust:** Presigned URLs expire — set the shortest workable lifetime. Persistent objects bill by GB·month; set a TTL/lifecycle so unused blobs are reclaimed.
