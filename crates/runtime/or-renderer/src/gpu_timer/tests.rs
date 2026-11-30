use super::*;

/// A device with the timer's features, or a recorded skip.
fn gpu(test: &str) -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: crate::instance::software_asked(),
    })) {
        Ok(adapter) => adapter,
        Err(e) => {
            or_test_support::skip_device(test, format_args!("no wgpu adapter: {e}"));
            return None;
        }
    };
    if !adapter.features().contains(FEATURES) {
        or_test_support::skip_device(test, format_args!("the adapter has no timestamp queries"));
        return None;
    }
    match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("gpu-timer-test"),
        required_features: FEATURES,
        required_limits: adapter.limits(),
        ..Default::default()
    })) {
        Ok(pair) => Some(pair),
        Err(e) => {
            or_test_support::skip_device(test, format_args!("device init failed: {e}"));
            None
        }
    }
}

#[test]
fn a_frame_begun_while_the_last_is_unread_leaves_the_last_to_be_read() {
    let Some((device, queue)) =
        gpu("a_frame_begun_while_the_last_is_unread_leaves_the_last_to_be_read")
    else {
        return;
    };
    let timer = GpuTimer::new(&device, &queue).expect("the device has the features");
    let mut first = device.create_command_encoder(&Default::default());
    timer.begin(&mut first);
    timer.mark(&mut first, "first");
    timer.end(&mut first);
    // The second begins before the first was read: it records nothing and keeps the first's stages
    let mut second = device.create_command_encoder(&Default::default());
    timer.begin(&mut second);
    timer.mark(&mut second, "second");
    timer.end(&mut second);
    assert_eq!(*timer.marks.borrow(), ["first"]);
    queue.submit([first.finish(), second.finish()]);
    for _ in 0..1000 {
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the device finishes");
        timer.collect(&device);
        if timer.phase.get() == Phase::Idle {
            break;
        }
    }
    assert_eq!(timer.last().len(), 1);
    assert_eq!(timer.last()[0].0, "first");
}
