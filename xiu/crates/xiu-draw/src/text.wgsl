struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) texel: vec2f,
    @location(1) tint: vec4f,
    @location(2) @interpolate(flat) kind: u32,
}

@vertex fn vs(@builtin(vertex_index) index: u32, @location(0) rect: vec4f,
              @location(1) atlas: vec4f, @location(2) tint: vec4f, @location(3) kind: u32) -> Vertex {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    return Vertex(vec4f(rect.xy + corner * rect.zw, 0, 1),
                  atlas.xy + corner * atlas.zw, tint, kind);
}

@group(0) @binding(0) var mask: texture_2d<f32>;
@group(0) @binding(1) var colour: texture_2d<f32>;
override srgb_target: bool = false;

@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    if v.kind == 0u { return v.tint; }
    if v.kind == 1u {
        return vec4f(v.tint.rgb, textureLoad(mask, vec2i(v.texel), 0).r * v.tint.a);
    }
    let c = textureLoad(colour, vec2i(v.texel), 0);
    if srgb_target {
        let rgb = select(pow((c.rgb + 0.055) / 1.055, vec3f(2.4)), c.rgb / 12.92, c.rgb <= vec3f(0.04045));
        return vec4f(rgb, c.a);
    }
    return c;
}
