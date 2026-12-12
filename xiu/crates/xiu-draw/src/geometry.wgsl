// One dynamic uniform slot per command. Coordinates are in local CSS pixels
// until the affine maps them into the render attachment's device pixels.
struct Paint {
    view: vec4f, // NDC scale, device-space top left of the shape relative to the target
    affine: vec4f,
    rect: vec4f, // width, height, antialias padding x/y
    options: vec4f, // mode, mask present, target origin relative to mask origin
    rx: vec4f,
    ry: vec4f,
    widths: vec4f,
    colors: array<vec4f, 4>, // premultiplied
};
@group(0) @binding(0) var<uniform> paint: Paint;
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var clip: texture_2d<f32>;
@group(1) @binding(2) var image_filter: sampler;

const ROUNDED: u32 = 1;
const RING: u32 = 2;
const SIDES: u32 = 3;
const IMAGE: u32 = 4;
const CLIP: u32 = 5;

struct Vertex {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) tint: vec4f,
};

@vertex fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) side: u32) -> Vertex {
    let uv = vec2f(f32(vertex & 1u), f32(vertex >> 1u));
    let size = paint.rect.xy;
    var local = uv * size + (2. * uv - 1.) * paint.rect.zw;
    if u32(paint.options.x) == SIDES {
        // The strip contains two adjacent outer corners then the corresponding
        // inner corners. The four instances share identical miter vertices.
        let outer = array<vec2f,4>(vec2f(0.),vec2f(size.x,0.),size,vec2f(0.,size.y));
        // Opposite widths can exhaust either axis. Collapse that span so
        // the strips meet without folding over or leaving the border box.
        let low = min(paint.widths.wx, size);
        let high = max(size - paint.widths.yz, low);
        let point = outer[(side + (vertex & 1u)) % 4u];
        local = select(point, clamp(point, low, high), vertex >= 2u);
    }
    let pixel = paint.view.zw + paint.affine.xy * local.x + paint.affine.zw * local.y;
    var out: Vertex;
    out.pos = vec4f(pixel * paint.view.xy + vec2f(-1.,1.), 0., 1.);
    out.local = local;
    out.tint = paint.colors[side];
    return out;
}

// Signed distance (positive inside) to a corner's limiting ellipse, in its
// outer quadrant. The implicit ellipse divided by its gradient has unit slope
// at the outline. Outside that quadrant the straight box edges set the limit.
fn corner(q: vec2f, radius: vec2f, edge: f32) -> f32 {
    if all(radius > vec2f(0.)) && all(q > vec2f(0.)) {
        let p = q / radius;
        let len = length(p);
        let gradient = length(p / (max(len, 1e-8) * radius));
        return min(edge, (1.-len) / max(gradient, 1e-8));
    }
    return edge;
}

fn distance_to_box(p: vec2f, size: vec2f, rx: vec4f, ry: vec4f) -> f32 {
    let edges = min(p, size-p);
    var edge = min(edges.x, edges.y);
    let tl = vec2f(rx.x,ry.x);
    let tr = vec2f(rx.y,ry.y);
    let br = vec2f(rx.z,ry.z);
    let bl = vec2f(rx.w,ry.w);
    edge = corner(tl-p,tl,edge);
    edge = corner(tr-vec2f(size.x-p.x,p.y),tr,edge);
    edge = corner(br-(size-p),br,edge);
    edge = corner(bl-vec2f(p.x,size.y-p.y),bl,edge);
    return edge;
}

fn coverage(d: f32) -> f32 {
    let device_pixel = length(vec2f(dpdx(d), dpdy(d)));
    return clamp(0.5 + d / max(device_pixel, 1e-8), 0., 1.);
}

// At a given inward distance from the horizontal edge, how far from the
// vertical edge does the quarter ellipse start?
fn corner_inset(y: f32, rx: f32, ry: f32) -> f32 {
    if ry <= 0. { return 0.; }
    let t = clamp(1. - y / ry, 0., 1.);
    return rx * (1. - sqrt(1. - t * t));
}

// Intersect a local horizontal span with one pair of device-pixel edges.
fn cut_span(span: vec2f, slope: f32, offset: f32) -> vec2f {
    if slope == 0. {
        return select(span, vec2f(1., 0.), abs(offset) > 0.5);
    }
    let ends = (vec2f(-0.5, 0.5) - offset) / slope;
    return vec2f(max(span.x, min(ends.x, ends.y)), min(span.y, max(ends.x, ends.y)));
}

// Opposite sides of a narrow shape can fall inside the same derivative quad:
// both centers then see the same signed distance even as the shape crosses both
// pixels. Integrate horizontal slices over just the local y interval shared by
// the shape and pixel. Each slice clips the ellipse and the transformed pixel
// analytically in x. Four-point Gauss-Legendre quadrature integrates in y.
fn thin_coverage(p: vec2f, size: vec2f, rx: vec4f, ry: vec4f, footprint: vec2f) -> f32 {
    let y0 = max(p.y - 0.5 * footprint.y, 0.);
    let height = max(0., min(p.y + 0.5 * footprint.y, size.y) - y0);
    let sample_y = vec4f(0.06943184, 0.33000948, 0.66999052, 0.93056816);
    let weight = vec4f(0.17392742, 0.32607258, 0.32607258, 0.17392742);
    var width = 0.;
    for (var i = 0u; i < 4u; i++) {
        let y = y0 + height * sample_y[i];
        let left = max(corner_inset(y, rx.x, ry.x), corner_inset(size.y - y, rx.w, ry.w));
        let right = max(corner_inset(y, rx.y, ry.y), corner_inset(size.y - y, rx.z, ry.z));
        var span = vec2f(left, size.x - right) - p.x;
        let offset = paint.affine.zw * (y - p.y);
        span = cut_span(span, paint.affine.x, offset.x);
        span = cut_span(span, paint.affine.y, offset.y);
        width += weight[i] * max(span.y - span.x, 0.);
    }
    let det = paint.affine.x * paint.affine.w - paint.affine.y * paint.affine.z;
    return clamp(width * height * abs(det), 0., 1.);
}

fn box_coverage(p: vec2f, size: vec2f, rx: vec4f, ry: vec4f) -> f32 {
    let footprint = abs(dpdx(p)) + abs(dpdy(p));
    let sdf = coverage(distance_to_box(p, size, rx, ry));
    let axis_aligned = all(paint.affine.yz == vec2f(0.)) || all(paint.affine.xw == vec2f(0.));
    if axis_aligned && all(rx * ry == vec4f(0.)) {
        let overlap = min(p + 0.5 * footprint, size) - max(p - 0.5 * footprint, vec2f(0.));
        let fraction = clamp(overlap / max(footprint, vec2f(1e-30)), vec2f(0.), vec2f(1.));
        return fraction.x * fraction.y;
    }
    if any(size <= 2. * footprint) {
        return thin_coverage(p, size, rx, ry, footprint);
    }
    return sdf;
}

@fragment fn fs(in: Vertex) -> @location(0) vec4f {
    let mode = u32(paint.options.x);
    var color = in.tint;
    if mode == IMAGE {
        color *= textureSampleLevel(picture, image_filter, in.local/paint.rect.xy, 0.);
    } else if mode == ROUNDED || mode == RING || mode == CLIP {
        var alpha = box_coverage(in.local, paint.rect.xy, paint.rx, paint.ry);
        let inner = paint.rect.xy - paint.widths.wx - paint.widths.yz;
        if mode == RING && all(inner > vec2f(0.)) {
            let rx = max(vec4f(0.), paint.rx - paint.widths.wyyw);
            let ry = max(vec4f(0.), paint.ry - paint.widths.xxzz);
            let hole = box_coverage(in.local-paint.widths.wx, inner, rx, ry);
            alpha = max(0., alpha - hole);
        }
        color *= alpha;
    }
    if paint.options.y != 0. {
        let texel = vec2i(in.pos.xy) + vec2i(paint.options.zw);
        // Explicit bounds also handle GL's unspecified out-of-range texelFetch.
        if any(texel < vec2i(0)) || any(texel >= vec2i(textureDimensions(clip))) {
            return vec4f(0.);
        }
        let mask = textureLoad(clip, texel, 0).r;
        if mode == CLIP {
            // Intersect coverage, so repeating a fractional edge leaves it unchanged.
            // For distinct edges in one pixel this is an upper bound on their overlap.
            return vec4f(min(color.r, mask));
        }
        color *= mask;
    }
    return color;
}
