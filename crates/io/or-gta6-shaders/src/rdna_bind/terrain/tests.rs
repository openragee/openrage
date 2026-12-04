use super::*;

#[test]
fn the_feedback_texture_s_writes_are_taken_out_and_a_read_of_it_is_refused() {
    let text = "@group(1) @binding(29) var feedback: texture_storage_2d<rgba16float, write>;
@fragment fn main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    if at.x > 2.0 {
        textureStore(feedback, vec2<i32>(at.xy), vec4<f32>(1.0));
    }
    return vec4<f32>(0.5);
}";
    let mut module = naga::front::wgsl::parse_str(text).unwrap();
    assert_eq!(unwritten(&mut module, (1, 29)), Ok(()));
    let written = super::super::shading::wgsl(&module).expect("the stage is valid");
    assert!(!written.contains("textureStore"), "{written}");
    assert!(written.contains("texture_2d<f32>"), "{written}");

    let read = text.replace("write>", "read_write>").replace(
        "return vec4<f32>(0.5);",
        "return textureLoad(feedback, vec2<i32>(0));",
    );
    let mut module = naga::front::wgsl::parse_str(&read).unwrap();
    assert_eq!(unwritten(&mut module, (1, 29)), Err(Unfed::TerrainFeedback));
    // Through the feeds: only a binding fed as the feedback is touched.
    let feeds = [Fed {
        group: 1,
        binding: 29,
        feed: Feed::Terrain(Terrain::Feedback),
        header: None,
    }];
    let mut module = naga::front::wgsl::parse_str(text).unwrap();
    assert_eq!(held(&mut module, &feeds), Ok(()));
    let written = super::super::shading::wgsl(&module).unwrap();
    assert!(!written.contains("textureStore"), "{written}");
}
