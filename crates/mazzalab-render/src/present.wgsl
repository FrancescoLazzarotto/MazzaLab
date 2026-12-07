// Puts a finished stage frame on a window: a triangle that covers the
// viewport, which is the stage's shape fitted into the window.
@group(0) @binding(0) var stage: texture_2d<f32>;
@group(0) @binding(1) var stage_sampler: sampler;

struct Varying {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) index: u32) -> Varying {
    // (0,0) (2,0) (0,2) in uv covers the unit square.
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: Varying;
    out.clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fragment_main(input: Varying) -> @location(0) vec4<f32> {
    // The frame is premultiplied over black, so its colour is what shows.
    return vec4<f32>(textureSample(stage, stage_sampler, input.uv).rgb, 1.0);
}
