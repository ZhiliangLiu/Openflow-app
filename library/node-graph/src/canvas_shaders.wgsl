struct CanvasUniforms {
    viewport_size: vec2<f32>,
    camera_origin: vec2<f32>,
    zoom: f32,
    grid_spacing: f32,
    grid_radius: f32,
    show_grid: u32,
    background_color: vec4<f32>,
    grid_color: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> uniforms: CanvasUniforms;

struct GridVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) screen_position: vec2<f32>,
}

@vertex
fn vs_grid(@builtin(vertex_index) vertex_index: u32) -> GridVertexOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let ndc = positions[vertex_index];
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    var out: GridVertexOut;
    out.clip_position = vec4<f32>(ndc, 0.0, 1.0);
    out.screen_position = uv * uniforms.viewport_size;
    return out;
}

@fragment
fn fs_grid(input: GridVertexOut) -> @location(0) vec4<f32> {
    var color = uniforms.background_color;
    if uniforms.show_grid == 0u || uniforms.grid_spacing <= 0.0 || uniforms.zoom <= 0.0 {
        return color;
    }
    var spacing = uniforms.grid_spacing;
    for (var step: u32 = 0u; step < 12u; step = step + 1u) {
        if spacing * uniforms.zoom >= 12.0 {
            break;
        }
        spacing = spacing * 2.0;
    }
    let world_position = (input.screen_position - uniforms.camera_origin) / uniforms.zoom;
    let nearest = round(world_position / spacing) * spacing;
    let delta_screen = (world_position - nearest) * uniforms.zoom;
    let distance = length(delta_screen);
    let aa = max(fwidth(distance), 0.75);
    let alpha = 1.0 - smoothstep(uniforms.grid_radius - aa * 0.5, uniforms.grid_radius + aa * 0.5, distance);
    let blended = mix(color.rgb, uniforms.grid_color.rgb, alpha * uniforms.grid_color.a);
    return vec4<f32>(blended, 1.0);
}

struct EdgeInstance {
    @location(0) point0: vec2<f32>,
    @location(1) point1: vec2<f32>,
    @location(2) point2: vec2<f32>,
    @location(3) point3: vec2<f32>,
    @location(4) color: vec4<f32>,
    @location(5) width_and_style: vec2<f32>,
}

struct EdgeVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) screen_position: vec2<f32>,
    @location(1) point0: vec2<f32>,
    @location(2) point1: vec2<f32>,
    @location(3) point2: vec2<f32>,
    @location(4) point3: vec2<f32>,
    @location(5) color: vec4<f32>,
    @location(6) width_and_style: vec2<f32>,
}

@vertex
fn vs_edge(@builtin(vertex_index) vertex_index: u32, instance: EdgeInstance) -> EdgeVertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let min_xy = min(min(instance.point0, instance.point1), min(instance.point2, instance.point3));
    let max_xy = max(max(instance.point0, instance.point1), max(instance.point2, instance.point3));
    let pad = instance.width_and_style.x * 0.5 + 2.5;
    let origin = min_xy - vec2<f32>(pad, pad);
    let extent = (max_xy - min_xy) + vec2<f32>(pad * 2.0, pad * 2.0);
    let screen_position = origin + corners[vertex_index] * extent;
    let ndc = vec2<f32>(
        (screen_position.x / uniforms.viewport_size.x) * 2.0 - 1.0,
        1.0 - (screen_position.y / uniforms.viewport_size.y) * 2.0,
    );
    var out: EdgeVertexOut;
    out.clip_position = vec4<f32>(ndc, 0.0, 1.0);
    out.screen_position = screen_position;
    out.point0 = instance.point0;
    out.point1 = instance.point1;
    out.point2 = instance.point2;
    out.point3 = instance.point3;
    out.color = instance.color;
    out.width_and_style = instance.width_and_style;
    return out;
}

fn distance_to_segment(point: vec2<f32>, start: vec2<f32>, end: vec2<f32>) -> f32 {
    let ab = end - start;
    let denom = dot(ab, ab);
    if denom <= 0.00001 {
        return length(point - start);
    }
    let t = clamp(dot(point - start, ab) / denom, 0.0, 1.0);
    return length(point - (start + ab * t));
}

fn eval_cubic(p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>, p3: vec2<f32>, t: f32) -> vec2<f32> {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    return p0 * (uu * u) + p1 * (3.0 * uu * t) + p2 * (3.0 * u * tt) + p3 * (tt * t);
}

@fragment
fn fs_edge(input: EdgeVertexOut) -> @location(0) vec4<f32> {
    var min_distance = 100000.0;
    if input.width_and_style.y < 0.5 {
        min_distance = distance_to_segment(input.screen_position, input.point0, input.point3);
    } else {
        var previous = input.point0;
        for (var step: u32 = 1u; step <= 12u; step = step + 1u) {
            let t = f32(step) / 12.0;
            let current = eval_cubic(input.point0, input.point1, input.point2, input.point3, t);
            min_distance = min(min_distance, distance_to_segment(input.screen_position, previous, current));
            previous = current;
        }
    }
    let half_width = input.width_and_style.x * 0.5;
    let aa = max(fwidth(min_distance), 0.75);
    let coverage = 1.0 - smoothstep(half_width - aa * 0.5, half_width + aa * 0.5, min_distance);
    let alpha = coverage * input.color.a;
    if alpha <= 0.001 {
        discard;
    }
    return vec4<f32>(input.color.rgb * alpha, alpha);
}

struct CardInstance {
    @location(0) bounds: vec4<f32>,
    @location(1) fill_color: vec4<f32>,
    @location(2) border_color: vec4<f32>,
    @location(3) strip_color: vec4<f32>,
    @location(4) params: vec4<f32>,
}

struct CardVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) local_position: vec2<f32>,
    @location(1) card_size: vec2<f32>,
    @location(2) fill_color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) strip_color: vec4<f32>,
    @location(5) params: vec4<f32>,
}

@vertex
fn vs_card(@builtin(vertex_index) vertex_index: u32, instance: CardInstance) -> CardVertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let shadow_pad = instance.params.z;
    let card_origin = instance.bounds.xy;
    let card_size = instance.bounds.zw;
    let expanded_origin = card_origin - vec2<f32>(shadow_pad, shadow_pad);
    let expanded_size = card_size + vec2<f32>(shadow_pad * 2.0, shadow_pad * 2.0);
    let screen_position = expanded_origin + corners[vertex_index] * expanded_size;
    let ndc = vec2<f32>(
        (screen_position.x / uniforms.viewport_size.x) * 2.0 - 1.0,
        1.0 - (screen_position.y / uniforms.viewport_size.y) * 2.0,
    );
    var out: CardVertexOut;
    out.clip_position = vec4<f32>(ndc, 0.0, 1.0);
    out.local_position = screen_position - card_origin;
    out.card_size = card_size;
    out.fill_color = instance.fill_color;
    out.border_color = instance.border_color;
    out.strip_color = instance.strip_color;
    out.params = instance.params;
    return out;
}

fn sd_rounded_box(point: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let clamped_radius = min(radius, min(half_size.x, half_size.y));
    let q = abs(point) - half_size + vec2<f32>(clamped_radius, clamped_radius);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - clamped_radius;
}

@fragment
fn fs_card(input: CardVertexOut) -> @location(0) vec4<f32> {
    let half_size = input.card_size * 0.5;
    let centered = input.local_position - half_size;
    let radius = input.params.x;
    let border_width = input.params.y;
    let shadow_blur = input.params.z;
    let strip_height = input.params.w;

    let distance = sd_rounded_box(centered, half_size, radius);
    let aa = max(fwidth(distance), 0.75);

    var output = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    if shadow_blur > 0.5 {
        let shadow_distance = sd_rounded_box(centered - vec2<f32>(0.0, shadow_blur * 0.2), half_size, radius);
        let shadow_alpha = (1.0 - smoothstep(-shadow_blur * 0.25, shadow_blur, shadow_distance)) * 0.22;
        output = vec4<f32>(0.0, 0.0, 0.0, shadow_alpha);
    }

    let body_mask = 1.0 - smoothstep(-aa * 0.5, aa * 0.5, distance);
    if body_mask > 0.001 {
        var surface = input.fill_color;
        if strip_height > 0.0 && input.strip_color.a > 0.001 {
            let strip_mask = 1.0 - smoothstep(strip_height - aa * 0.5, strip_height + aa * 0.5, input.local_position.y);
            surface = mix(surface, input.strip_color, strip_mask * input.strip_color.a);
        }
        if border_width > 0.0 && input.border_color.a > 0.001 {
            let inner_mask = 1.0 - smoothstep(-border_width - aa * 0.5, -border_width + aa * 0.5, distance);
            let border_factor = clamp(1.0 - inner_mask, 0.0, 1.0) * input.border_color.a;
            surface = vec4<f32>(mix(surface.rgb, input.border_color.rgb, border_factor), max(surface.a, input.border_color.a));
        }
        let premul = vec4<f32>(surface.rgb * surface.a * body_mask, surface.a * body_mask);
        output = premul + output * (1.0 - premul.a);
    }

    if output.a <= 0.001 {
        discard;
    }
    return output;
}

struct CircleInstance {
    @location(0) center_and_radius: vec4<f32>,
    @location(1) fill_color: vec4<f32>,
    @location(2) border_color: vec4<f32>,
}

struct CircleVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) offset: vec2<f32>,
    @location(1) radius: f32,
    @location(2) border_width: f32,
    @location(3) fill_color: vec4<f32>,
    @location(4) border_color: vec4<f32>,
}

@vertex
fn vs_circle(@builtin(vertex_index) vertex_index: u32, instance: CircleInstance) -> CircleVertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
    );
    let radius = instance.center_and_radius.z;
    let pad = radius + 2.0;
    let offset = corners[vertex_index] * pad;
    let screen_position = instance.center_and_radius.xy + offset;
    let ndc = vec2<f32>(
        (screen_position.x / uniforms.viewport_size.x) * 2.0 - 1.0,
        1.0 - (screen_position.y / uniforms.viewport_size.y) * 2.0,
    );
    var out: CircleVertexOut;
    out.clip_position = vec4<f32>(ndc, 0.0, 1.0);
    out.offset = offset;
    out.radius = radius;
    out.border_width = instance.center_and_radius.w;
    out.fill_color = instance.fill_color;
    out.border_color = instance.border_color;
    return out;
}

@fragment
fn fs_circle(input: CircleVertexOut) -> @location(0) vec4<f32> {
    let distance = length(input.offset) - input.radius;
    let aa = max(fwidth(distance), 0.75);
    let outer_mask = 1.0 - smoothstep(-aa * 0.5, aa * 0.5, distance);
    if outer_mask <= 0.001 {
        discard;
    }
    var color = input.fill_color;
    if input.border_width > 0.0 && input.border_color.a > 0.001 {
        let inner_mask = 1.0 - smoothstep(-input.border_width - aa * 0.5, -input.border_width + aa * 0.5, distance);
        let border_factor = clamp(1.0 - inner_mask, 0.0, 1.0) * input.border_color.a;
        color = vec4<f32>(mix(color.rgb, input.border_color.rgb, border_factor), max(color.a, input.border_color.a));
    }
    let alpha = color.a * outer_mask;
    return vec4<f32>(color.rgb * alpha, alpha);
}
