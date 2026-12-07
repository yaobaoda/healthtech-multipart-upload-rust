mod healthtech_upload;

use healthtech_upload::{prepare_media_upload, AppointmentMedia, InfraiClient};
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

pub fn block_on<F: Future>(mut future: F) -> F::Output {
    fn no_op(_: *const ()) {}
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, no_op, no_op, no_op);
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut context = Context::from_waker(&waker);
    let mut future = unsafe { Pin::new_unchecked(&mut future) };
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
    }
}

fn main() {
    let mut client = InfraiClient::from_env().expect("set INFRAI_API_KEY before running");
    let bucket = format!("health-media-{}", std::process::id());
    let media = AppointmentMedia {
        appointment_id: "apt-204".to_owned(),
        object_key: "appointments/apt-204/scan.dcm".to_owned(),
        content_type: "application/dicom".to_owned(),
        bytes: 5_242_881,
    };
    let plan = block_on(prepare_media_upload(&mut client, &bucket, media))
        .expect("upload plan should complete");
    client
        .delete_bucket(&bucket)
        .expect("verification cleanup should complete");
    println!(
        "upload_id={} parts={:?} notification={}",
        plan.upload_id, plan.part_numbers, plan.notification
    );
}
