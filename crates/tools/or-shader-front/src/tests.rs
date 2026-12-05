use super::*;

#[test]
fn the_identity_names_the_vendored_revision_the_licence_notice_records() {
    let identity = identity();
    let prefix = format!("dxbc-spirv {VENDORED_REVISION} ");
    let hash = identity
        .strip_prefix(&prefix)
        .expect("the revision leads the identity");
    assert_eq!(hash.len(), 16, "{identity}");
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{identity}");
    assert!(
        include_str!("../../../../LICENSE-third-party.md").contains(VENDORED_REVISION),
        "LICENSE-third-party.md names another revision of dxbc-spirv"
    );
}

#[cfg(feature = "native")]
mod native {
    use super::*;

    fn dwords(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// A signature part with one element: its semantic name, system value, register and mask.
    fn signature(name: &str, system_value: u32, register: u32, mask: u8) -> Vec<u8> {
        let mut out = dwords(&[1, 8, 32, 0, system_value, 3, register]);
        out.extend_from_slice(&[mask, 0, 0, 0]);
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        out
    }

    /// A container holding `program` as its `SHDR`, with the signatures of a pixel shader that writes `SV_Target`.
    fn container_with(program: &[u32]) -> Vec<u8> {
        container_reading(program, signature("SV_Position", 1, 0, 15))
    }

    /// [`container_with`] reading the input signature `isgn`.
    fn container_reading(program: &[u32], isgn: Vec<u8>) -> Vec<u8> {
        let parts = [
            (*b"ISGN", isgn),
            (*b"OSGN", signature("SV_Target", 0, 0, 15)),
            (*b"SHDR", dwords(program)),
        ];
        let table_end = 32 + parts.len() * 4;
        let mut offsets = Vec::new();
        let mut body = Vec::new();
        for (tag, data) in &parts {
            offsets.push((table_end + body.len()) as u32);
            body.extend_from_slice(tag);
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(data);
        }
        let mut out = b"DXBC".to_vec();
        out.extend_from_slice(&[0; 16]);
        out.extend_from_slice(&[1, 0, 0, 0]);
        out.extend_from_slice(&((table_end + body.len()) as u32).to_le_bytes());
        out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
        for offset in offsets {
            out.extend_from_slice(&offset.to_le_bytes());
        }
        out.extend(body);
        out
    }

    /// A `ps_4_0` that writes the colour (1, 0, 0, 1): `dcl_output o0.xyzw`, `mov o0.xyzw, l(1, 0, 0, 1)`, `ret`.
    fn red_pixel_shader() -> Vec<u8> {
        container_with(&[
            0x40,
            14,
            0x0300_0065,
            0x0010_20f2,
            0,
            0x0800_0036,
            0x0010_20f2,
            0,
            0x4002,
            0x3f80_0000,
            0,
            0,
            0x3f80_0000,
            0x0100_003e,
        ])
    }

    /// A `ps_4_0` that samples `t{texture}` through `s{sampler}` at its first texture coordinate and scales the result by `cb{buffer}[0]`.
    fn textured_pixel_shader(buffer: u32, texture: u32, sampler: u32) -> Vec<u8> {
        let program = [
            0x40,
            39,
            // dcl_constantbuffer cb[buffer][1], immediateIndexed
            0x0400_0059,
            0x0020_8e4a,
            buffer,
            1,
            // dcl_sampler s[sampler], mode_default
            0x0300_005a,
            0x0010_6000,
            sampler,
            // dcl_resource_texture2d (float, float, float, float) t[texture]
            0x0400_1858,
            0x0010_7000,
            texture,
            0x5555,
            // dcl_input_ps linear v0.xy
            0x0300_1062,
            0x0010_1032,
            0,
            // dcl_output o0.xyzw
            0x0300_0065,
            0x0010_20f2,
            0,
            // dcl_temps 1
            0x0200_0068,
            1,
            // sample r0.xyzw, v0.xyxx, t[texture].xyzw, s[sampler]
            0x0900_0045,
            0x0010_00f2,
            0,
            0x0010_1046,
            0,
            0x0010_7e46,
            texture,
            0x0010_6000,
            sampler,
            // mul o0.xyzw, r0.xyzw, cb[buffer][0].xyzw
            0x0800_0038,
            0x0010_20f2,
            0,
            0x0010_0e46,
            0,
            0x0020_8e46,
            buffer,
            0,
            // ret
            0x0100_003e,
        ];
        container_reading(&program, signature("TEXCOORD", 0, 0, 3))
    }

    fn words(bytes: &[u8]) -> Vec<u32> {
        bytes
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    /// The execution model of every entry point in the module.
    fn entry_models(words: &[u32]) -> Vec<u32> {
        let mut models = Vec::new();
        let mut at = 5;
        while at < words.len() {
            let count = (words[at] >> 16) as usize;
            if words[at] & 0xffff == 15 {
                models.push(words[at + 1]);
            }
            at += count.max(1);
        }
        models
    }

    #[test]
    fn a_pixel_shader_that_writes_a_colour_becomes_a_fragment_module() {
        let spirv = dxbc_to_spirv(&red_pixel_shader()).expect("the translator takes the shader");
        let words = words(&spirv);
        assert_eq!(words[0], 0x0723_0203, "the SPIR-V magic number");
        assert_eq!(words[1] >> 16, 1, "version 1.x");
        assert_eq!(entry_models(&words), vec![4], "one fragment entry point");
    }

    #[test]
    fn a_register_the_layout_has_no_room_for_refuses_the_shader_and_says_which() {
        let blob = textured_pixel_shader(16, 5, 2);
        let Err(FrontError::Refused(message)) = dxbc_to_spirv(&blob) else {
            panic!("a constant buffer at b16 is past the window");
        };
        assert!(message.contains("constant buffer b16"), "{message}");
    }

    #[test]
    fn the_same_shader_translates_to_the_same_bytes_each_time() {
        let blob = red_pixel_shader();
        assert_eq!(dxbc_to_spirv(&blob).unwrap(), dxbc_to_spirv(&blob).unwrap());
    }

    #[test]
    fn bytes_that_are_not_a_container_are_refused_with_the_translators_message() {
        let Err(FrontError::Refused(message)) = dxbc_to_spirv(b"not a shader at all, no") else {
            panic!("expected a refusal");
        };
        assert!(message.contains("not a DXBC container"), "{message}");
        assert!(matches!(dxbc_to_spirv(&[]), Err(FrontError::Refused(_))));
    }

    #[test]
    fn a_container_cut_short_is_refused_and_not_translated() {
        let blob = red_pixel_shader();
        assert!(dxbc_to_spirv(&blob[..blob.len() - 20]).is_err());
    }
}
