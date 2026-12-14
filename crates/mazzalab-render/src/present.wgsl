// Puts a finished stage frame on a window, or on a texture the same shape:
// a triangle that covers the viewport, which is the stage's shape fitted into
// the window. Each pixel of the output is taken back to the point of the
// stage that lands on it (the mesh warp, then the corner pin), blacked out
// where a mask lies, faded where the edges overlap a neighbouring projector,
// or drawn as an alignment grid.
struct Projection {
    // The matrix from a point of the output to a point of the stage, a row
    // each (the fourth value is padding).
    inverse_x: vec4<f32>,
    inverse_y: vec4<f32>,
    inverse_w: vec4<f32>,
    // The blend widths: left, right, top, bottom, as fractions of the stage.
    blend: vec4<f32>,
    // The display's gamma, whether to show the grid, whether the mesh bends
    // the picture.
    params: vec4<f32>,
    // How many corners each of the four masks has (0 is no mask).
    mask_sizes: vec4<f32>,
    // How far each control point of the mesh is pushed (xy), row by row.
    mesh: array<vec4<f32>, 25>,
    // The corners of the masks (xy), eight a mask.
    masks: array<vec4<f32>, 32>,
}

const MESH: i32 = 5;
const MASK_CORNERS: u32 = 8u;

@group(0) @binding(0) var stage: texture_2d<f32>;
@group(0) @binding(1) var stage_sampler: sampler;
@group(0) @binding(2) var<uniform> projection: Projection;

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

// How much of the picture shows at `t` from an edge faded over `width`.
fn edge_weight(t: f32, width: f32, gamma: f32) -> f32 {
    if (width <= 0.0) {
        return 1.0;
    }
    let x = clamp(t / width, 0.0, 1.0);
    var curve: f32;
    if (x < 0.5) {
        curve = 0.5 * pow(2.0 * x, 2.0);
    } else {
        curve = 1.0 - 0.5 * pow(2.0 * (1.0 - x), 2.0);
    }
    return pow(curve, 1.0 / max(gamma, 1.0));
}

// How far the mesh pushes the picture at `uv`: a Catmull-Rom spline through
// the control points, smooth over the whole output and exact at each point.
fn mesh_push(uv: vec2<f32>) -> vec2<f32> {
    let grid = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * f32(MESH - 1);
    let base = vec2<i32>(min(floor(grid), vec2<f32>(f32(MESH - 2))));
    let f = grid - vec2<f32>(base);
    let f2 = f * f;
    let f3 = f2 * f;
    let wx = array<f32, 4>(
        0.5 * (-f3.x + 2.0 * f2.x - f.x),
        0.5 * (3.0 * f3.x - 5.0 * f2.x + 2.0),
        0.5 * (-3.0 * f3.x + 4.0 * f2.x + f.x),
        0.5 * (f3.x - f2.x),
    );
    let wy = array<f32, 4>(
        0.5 * (-f3.y + 2.0 * f2.y - f.y),
        0.5 * (3.0 * f3.y - 5.0 * f2.y + 2.0),
        0.5 * (-3.0 * f3.y + 4.0 * f2.y + f.y),
        0.5 * (f3.y - f2.y),
    );
    var push = vec2<f32>(0.0);
    for (var j = 0; j < 4; j++) {
        let row = clamp(base.y + j - 1, 0, MESH - 1);
        for (var i = 0; i < 4; i++) {
            let column = clamp(base.x + i - 1, 0, MESH - 1);
            push += wx[i] * wy[j] * projection.mesh[row * MESH + column].xy;
        }
    }
    return push;
}

// Whether `uv` is inside the mask that starts at corner `first`, with `count`
// corners (the even-odd rule).
fn in_mask(uv: vec2<f32>, first: u32, count: u32) -> bool {
    var inside = false;
    var previous = count - 1u;
    for (var i = 0u; i < count; i++) {
        let a = projection.masks[first + i].xy;
        let b = projection.masks[first + previous].xy;
        if ((a.y > uv.y) != (b.y > uv.y)
            && uv.x < (b.x - a.x) * (uv.y - a.y) / (b.y - a.y) + a.x) {
            inside = !inside;
        }
        previous = i;
    }
    return inside;
}

@fragment
fn fragment_main(input: Varying) -> @location(0) vec4<f32> {
    for (var m = 0u; m < 4u; m++) {
        let count = u32(projection.mask_sizes[m]);
        if (count >= 3u && in_mask(input.uv, m * MASK_CORNERS, count)) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
    }
    var uv = input.uv;
    if (projection.params.z > 0.5) {
        // The control points say where the picture goes: look back to where it came from.
        uv = uv - mesh_push(uv);
    }
    let at = vec3<f32>(uv, 1.0);
    let w = dot(projection.inverse_w.xyz, at);
    // No picture there: the corners do not make one, or the point is behind them.
    if (w <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let point = vec2<f32>(dot(projection.inverse_x.xyz, at), dot(projection.inverse_y.xyz, at)) / w;
    if (point.x < 0.0 || point.x > 1.0 || point.y < 0.0 || point.y > 1.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    if (projection.params.y > 0.5) {
        // A line every tenth of the stage (a hundredth wide), and round its edge.
        let cell = abs(fract(point * 10.0 + 0.5) - 0.5);
        let edge = min(min(point.x, 1.0 - point.x), min(point.y, 1.0 - point.y));
        let line = f32(cell.x < 0.1 || cell.y < 0.1 || edge < 0.01);
        return vec4<f32>(vec3<f32>(line), 1.0);
    }
    // The frame is premultiplied over black, so its colour is what shows.
    let color = textureSampleLevel(stage, stage_sampler, point, 0.0).rgb;
    let gamma = projection.params.x;
    let weight = edge_weight(point.x, projection.blend.x, gamma)
        * edge_weight(1.0 - point.x, projection.blend.y, gamma)
        * edge_weight(point.y, projection.blend.z, gamma)
        * edge_weight(1.0 - point.y, projection.blend.w, gamma);
    return vec4<f32>(color * weight, 1.0);
}
