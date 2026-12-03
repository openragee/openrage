use super::*;

fn wgsl(source: &str) -> naga::Module {
    naga::front::wgsl::parse_str(source).expect("the WGSL parses")
}

#[test]
fn a_sampler_is_a_comparison_sampler_only_when_the_module_says_so() {
    let found = requirements(&wgsl(
        "@group(0) @binding(0) var s: sampler;
         @group(0) @binding(1) var c: sampler_comparison;
         @group(0) @binding(2) var t: texture_depth_2d;
         @group(0) @binding(3) var f: texture_2d<f32>;
         @fragment fn main() -> @location(0) vec4<f32> {
             return textureSample(f, s, vec2<f32>(0.0))
                 + vec4<f32>(textureSampleCompare(t, c, vec2<f32>(0.0), 0.5));
         }",
    ))
    .unwrap();
    assert_eq!(found[0].resource, Resource::Sampler { comparison: false });
    assert_eq!(found[1].resource, Resource::Sampler { comparison: true });
}

#[test]
fn a_resource_becomes_the_layout_entry_that_holds_it() {
    let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
    let entry = Resource::Uniform { size: 64 }.layout_entry(9, both, false);
    assert_eq!((entry.binding, entry.visibility), (9, both));
    assert!(matches!(
        entry.ty,
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None
        }
    ));
    let sampler = Resource::Sampler { comparison: true }.layout_entry(1, both, false);
    assert!(matches!(
        sampler.ty,
        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)
    ));
    let texture = Resource::Texture {
        dimension: wgpu::TextureViewDimension::Cube,
        sample: wgpu::TextureSampleType::Float { filterable: true },
        multisampled: false,
    }
    .layout_entry(2, both, false);
    assert!(matches!(
        texture.ty,
        wgpu::BindingType::Texture {
            view_dimension: wgpu::TextureViewDimension::Cube,
            multisampled: false,
            ..
        }
    ));
}
