struct Panel {
    transform: mat4x4<f32>,
}
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}
@group(0) @binding(0) var<uniform> panel: Panel;
@group(0) @binding(1) var console: texture_2d<f32>;
@group(0) @binding(2) var nearest: sampler;

@vertex fn vs(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = vec2f(f32(index & 1u), f32(index >> 1u));
    return Vertex(panel.transform * vec4f(uv * vec2f(2, -2) + vec2f(-1, 1), 0, 1), uv);
}
@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    return textureSample(console, nearest, v.uv);
}
