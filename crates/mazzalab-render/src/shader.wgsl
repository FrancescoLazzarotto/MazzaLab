struct Frame {
    // The stage's size in pixels.
    stage: vec2<f32>,
    opacity: f32,
    _pad: f32,
    // The colour effects: a row each, the matrix's in xyz and the offset in w.
    color_r: vec4<f32>,
    color_g: vec4<f32>,
    color_b: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var picture_sampler: sampler;

struct Vertex {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
}

struct Varying {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex_main(input: Vertex) -> Varying {
    var out: Varying;
    // Stage pixels, y down, to clip space, y up.
    let x = input.position.x / frame.stage.x * 2.0 - 1.0;
    let y = 1.0 - input.position.y / frame.stage.y * 2.0;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = input.uv;
    return out;
}

@fragment
fn fragment_main(input: Varying) -> @location(0) vec4<f32> {
    let color = textureSample(picture, picture_sampler, input.uv);
    let adjusted = clamp(
        vec3<f32>(
            dot(frame.color_r.xyz, color.rgb) + frame.color_r.w,
            dot(frame.color_g.xyz, color.rgb) + frame.color_g.w,
            dot(frame.color_b.xyz, color.rgb) + frame.color_b.w,
        ),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    // Premultiplied: the picture's alpha and the layer's opacity.
    let alpha = color.a * frame.opacity;
    return vec4<f32>(adjusted * alpha, alpha);
}
