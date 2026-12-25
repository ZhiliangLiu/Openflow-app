struct CanvasUniforms {
    viewport_size: vec2<f32>,
    camera_origin: vec2<f32>,
    zoom: f32,
    grid_spacing: f32,
    grid_radius: f32,
    show_grid: u32,
    background_color: vec4<f32>,
    grid_color: vec4<f32>,
    scale_params: vec4<f32>,
    edge_dim_params: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> uniforms: CanvasUniforms;

const EDGE_DASHED: f32 = 32.0;
const DASH_LENGTH: f32 = 8.0;
const DASH_PERIOD: f32 = 14.0;
const DASH_STEPS_PER_UNIT: f32 = 256.0;

const MIN_EDGE_STRENGTH: f32 = 0.08;
const ARROW_SPREAD: f32 = 0.45;

fn world_to_screen_px(world_pos: vec2<f32>) -> vec2<f32> {
    return world_pos * uniforms.zoom + uniforms.camera_origin;
}

fn screen_to_ndc(screen_pos: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(
        (screen_pos.x / uniforms.viewport_size.x) * 2.0 - 1.0,
        1.0 - (screen_pos.y / uniforms.viewport_size.y) * 2.0,
    );
}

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
    let color = uniforms.background_color;
    if uniforms.show_grid == 0u || uniforms.grid_spacing <= 0.0 || uniforms.zoom <= 0.0 {
        return color;
    }
    let spacing = uniforms.grid_spacing;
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
    @location(8) @interpolate(flat, either) dash_start: f32,
    @location(1) @interpolate(flat, either) point0: vec2<f32>,
    @location(2) @interpolate(flat, either) point1: vec2<f32>,
    @location(3) @interpolate(flat, either) point2: vec2<f32>,
    @location(4) @interpolate(flat, either) point3: vec2<f32>,
    @location(5) @interpolate(flat, either) color: vec4<f32>,
    @location(6) @interpolate(flat, either) stroke: vec4<f32>,
    @location(7) @interpolate(flat, either) arrow_length: f32,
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
    let p0 = world_to_screen_px(instance.point0);
    let p1 = world_to_screen_px(instance.point1);
    let p2 = world_to_screen_px(instance.point2);
    let p3 = world_to_screen_px(instance.point3);
    let stroke_width = instance.width_and_style.x * uniforms.scale_params.x;
    let dash_steps = floor(instance.width_and_style.y / EDGE_DASHED);
    let packed_style = instance.width_and_style.y - dash_steps * EDGE_DASHED;
    let joins_end = packed_style >= 15.5;
    let start_and_style = select(packed_style, packed_style - 16.0, joins_end);
    let joins_start = start_and_style >= 7.5;
    let arrow_and_style = select(start_and_style, start_and_style - 8.0, joins_start);
    let has_arrow = arrow_and_style >= 3.5;
    let raw_style = select(arrow_and_style, arrow_and_style - 4.0, has_arrow);
    let arrow_length = select(0.0, uniforms.edge_dim_params.z, has_arrow);
    let is_dynamic = raw_style >= 1.5;
    let style = select(raw_style, raw_style - 2.0, is_dynamic);
    let strength = instance.color.a;
    let resting_strength = strength * mix(uniforms.edge_dim_params.y, 1.0, strength) * uniforms.edge_dim_params.x;
    let resting_color = vec4<f32>(
        mix(uniforms.background_color.rgb, instance.color.rgb, resting_strength),
        select(0.0, 1.0, resting_strength >= MIN_EDGE_STRENGTH),
    );
    let effective_color = select(resting_color, instance.color, is_dynamic);
    let pad = max(stroke_width * 0.5, arrow_length) + 2.5;

    let first_xy = min(min(p0, p1), min(p2, p3));
    let last_xy = max(max(p0, p1), max(p2, p3));
    let extent = last_xy - first_xy;
    let below_a_pixel = !joins_start && !joins_end && max(extent.x, extent.y) < 1.0;
    let min_xy = first_xy - vec2<f32>(pad, pad);
    let max_xy = last_xy + vec2<f32>(pad, pad);

    var out: EdgeVertexOut;
    out.dash_start = (dash_steps - 1.0) / DASH_STEPS_PER_UNIT;
    out.point0 = p0;
    out.point1 = p1;
    out.point2 = p2;
    out.point3 = p3;
    out.color = effective_color;
    out.stroke = vec4<f32>(
        stroke_width,
        style,
        select(0.0, 1.0, joins_start),
        select(0.0, 1.0, joins_end),
    );
    out.arrow_length = arrow_length;

    if stroke_width <= 0.0
        || effective_color.a <= 0.001
        || below_a_pixel
        || max_xy.x < 0.0
        || max_xy.y < 0.0
        || min_xy.x > uniforms.viewport_size.x
        || min_xy.y > uniforms.viewport_size.y
    {
        out.clip_position = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.screen_position = vec2<f32>(0.0, 0.0);
        return out;
    }

    let corner = corners[vertex_index];
    let chord = p3 - p0;
    let chord_len = length(chord);
    var screen_position: vec2<f32>;
    if chord_len > 0.001 {
        let axis_u = chord / chord_len;
        let axis_v = vec2<f32>(-axis_u.y, axis_u.x);
        var u_min: f32;
        var u_max: f32;
        var v_min: f32;
        var v_max: f32;
        if style < 0.5 {
            let u0 = dot(p0, axis_u);
            let u3 = dot(p3, axis_u);
            let v0 = dot(p0, axis_v);
            u_min = min(u0, u3) - pad;
            u_max = max(u0, u3) + pad;
            v_min = v0 - pad;
            v_max = v0 + pad;
        } else {
            let u0 = dot(p0, axis_u);
            let u1 = dot(p1, axis_u);
            let u2 = dot(p2, axis_u);
            let u3 = dot(p3, axis_u);
            let v0 = dot(p0, axis_v);
            let v1 = dot(p1, axis_v);
            let v2 = dot(p2, axis_v);
            let v3 = dot(p3, axis_v);
            u_min = min(min(u0, u1), min(u2, u3)) - pad;
            u_max = max(max(u0, u1), max(u2, u3)) + pad;
            v_min = min(min(v0, v1), min(v2, v3)) - pad;
            v_max = max(max(v0, v1), max(v2, v3)) + pad;
        }
        screen_position = axis_u * mix(u_min, u_max, corner.x) + axis_v * mix(v_min, v_max, corner.y);
    } else {
        screen_position = min_xy + corner * (max_xy - min_xy);
    }

    out.clip_position = vec4<f32>(screen_to_ndc(screen_position), 0.0, 1.0);
    out.screen_position = screen_position;
    return out;
}

fn distance_to_arrow(input: EdgeVertexOut) -> f32 {
    if input.arrow_length <= 0.0 {
        return 100000.0;
    }
    var heading = input.point3 - input.point2;
    if length(heading) <= 0.001 {
        heading = input.point3 - input.point0;
    }
    if length(heading) <= 0.001 {
        return 100000.0;
    }
    let forward = normalize(heading);
    let from_tip = input.screen_position - input.point3;
    let behind = -dot(from_tip, forward);
    let aside = abs(dot(from_tip, vec2<f32>(-forward.y, forward.x)));
    let flank = (aside - behind * ARROW_SPREAD) / sqrt(1.0 + ARROW_SPREAD * ARROW_SPREAD);
    return max(flank, behind - input.arrow_length);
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

fn distance_to_dashes(input: EdgeVertexOut) -> f32 {
    var nearest = 100000.0;
    var arc_length = 0.0;
    var travelled = 0.0;
    var previous = input.point0;
    for (var step: u32 = 1u; step <= 12u; step = step + 1u) {
        let t = f32(step) / 12.0;
        let current = eval_cubic(input.point0, input.point1, input.point2, input.point3, t);
        let segment = current - previous;
        let segment_length = length(segment);
        let direction = segment / max(segment_length, 0.0001);
        let from_previous = input.screen_position - previous;
        let along = clamp(dot(from_previous, direction), 0.0, segment_length);
        let distance = length(from_previous - direction * along);
        if distance < nearest {
            nearest = distance;
            arc_length = travelled + along;
        }
        travelled = travelled + segment_length;
        previous = current;
    }
    let position = (input.dash_start + arc_length / uniforms.zoom) % DASH_PERIOD;
    let gap = max(0.0, min(position - DASH_LENGTH, DASH_PERIOD - position)) * uniforms.zoom;
    return length(vec2<f32>(nearest, gap));
}

@fragment
fn fs_edge(input: EdgeVertexOut) -> @location(0) vec4<f32> {
    var min_distance = 100000.0;
    if input.stroke.y < 0.5 {
        min_distance = distance_to_segment(input.screen_position, input.point0, input.point3);
    } else if input.dash_start >= 0.0 {
        min_distance = distance_to_dashes(input);
    } else {
        var previous = input.point0;
        for (var step: u32 = 1u; step <= 12u; step = step + 1u) {
            let t = f32(step) / 12.0;
            let current = eval_cubic(input.point0, input.point1, input.point2, input.point3, t);
            min_distance = min(min_distance, distance_to_segment(input.screen_position, previous, current));
            previous = current;
        }
    }
    let half_width = input.stroke.x * 0.5;
    let aa = max(fwidth(min_distance), 0.75);
    let outside = min(min_distance - half_width, distance_to_arrow(input));
    let coverage = 1.0 - smoothstep(-aa * 0.5, aa * 0.5, outside);
    let alpha = coverage * input.color.a;
    let pixel = input.clip_position.xy;
    let from_start = pixel - input.point0;
    let from_end = pixel - input.point3;
    let cap_radius = half_width + aa;
    let before_start = input.stroke.z > 0.5
        && length(from_start) <= cap_radius
        && dot(from_start, input.point1 - input.point0) < 0.0;
    let after_end = input.stroke.w > 0.5
        && length(from_end) <= cap_radius
        && dot(from_end, input.point3 - input.point2) >= 0.0;
    if alpha <= 0.001 || before_start || after_end {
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
    let card_origin = world_to_screen_px(instance.bounds.xy);
    let card_size = instance.bounds.zw * uniforms.zoom;
    let raw_radius = instance.params.x;
    let radius = select(
        raw_radius * uniforms.zoom,
        max(-raw_radius * uniforms.zoom, 1.0),
        raw_radius < 0.0,
    );
    let border_width = instance.params.y * uniforms.scale_params.x;
    let shadow_pad = instance.params.z * uniforms.scale_params.x * uniforms.scale_params.z;
    let strip_height = instance.params.w * uniforms.scale_params.x;

    let expanded_origin = card_origin - vec2<f32>(shadow_pad, shadow_pad);
    let expanded_size = card_size + vec2<f32>(shadow_pad * 2.0, shadow_pad * 2.0);
    let expanded_max = expanded_origin + expanded_size;

    var out: CardVertexOut;
    out.card_size = card_size;
    out.fill_color = instance.fill_color;
    out.border_color = instance.border_color;
    out.strip_color = instance.strip_color;
    out.params = vec4<f32>(radius, border_width, shadow_pad, strip_height);

    if card_size.x <= 0.0
        || card_size.y <= 0.0
        || expanded_max.x < 0.0
        || expanded_max.y < 0.0
        || expanded_origin.x > uniforms.viewport_size.x
        || expanded_origin.y > uniforms.viewport_size.y
    {
        out.clip_position = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.local_position = vec2<f32>(0.0, 0.0);
        return out;
    }

    let screen_position = expanded_origin + corners[vertex_index] * expanded_size;
    out.clip_position = vec4<f32>(screen_to_ndc(screen_position), 0.0, 1.0);
    out.local_position = screen_position - card_origin;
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
        var surface_rgb = input.fill_color.rgb * input.fill_color.a;
        var surface_a = input.fill_color.a;
        if strip_height > 0.0 && input.strip_color.a > 0.001 {
            let strip_mask = 1.0 - smoothstep(strip_height - aa * 0.5, strip_height + aa * 0.5, input.local_position.y);
            let strip_a = strip_mask * input.strip_color.a;
            surface_rgb = input.strip_color.rgb * strip_a + surface_rgb * (1.0 - strip_a);
            surface_a = strip_a + surface_a * (1.0 - strip_a);
        }
        if border_width > 0.0 && input.border_color.a > 0.001 {
            let inner_mask = 1.0 - smoothstep(-border_width - aa * 0.5, -border_width + aa * 0.5, distance);
            let border_a = clamp(1.0 - inner_mask, 0.0, 1.0) * input.border_color.a;
            surface_rgb = input.border_color.rgb * border_a + surface_rgb * (1.0 - border_a);
            surface_a = border_a + surface_a * (1.0 - border_a);
        }
        let premul = vec4<f32>(surface_rgb * body_mask, surface_a * body_mask);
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
    let raw_radius = instance.center_and_radius.z;
    let center = world_to_screen_px(instance.center_and_radius.xy);
    let radius = select(
        raw_radius * uniforms.scale_params.x,
        uniforms.scale_params.y,
        raw_radius < 0.0,
    );
    let border_width = instance.center_and_radius.w * uniforms.scale_params.x;
    let pad = radius + 2.0;

    var out: CircleVertexOut;
    out.radius = radius;
    out.border_width = border_width;
    out.fill_color = instance.fill_color;
    out.border_color = instance.border_color;

    if (raw_radius < -1.5 && uniforms.scale_params.w < 0.5)
        || radius <= 0.0
        || center.x + pad < 0.0
        || center.y + pad < 0.0
        || center.x - pad > uniforms.viewport_size.x
        || center.y - pad > uniforms.viewport_size.y
    {
        out.clip_position = vec4<f32>(2.0, 2.0, 0.0, 1.0);
        out.offset = vec2<f32>(0.0, 0.0);
        return out;
    }

    let offset = corners[vertex_index] * pad;
    let screen_position = center + offset;
    out.clip_position = vec4<f32>(screen_to_ndc(screen_position), 0.0, 1.0);
    out.offset = offset;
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
    var surface_rgb = input.fill_color.rgb * input.fill_color.a;
    var surface_a = input.fill_color.a;
    if input.border_width > 0.0 && input.border_color.a > 0.001 {
        let inner_mask = 1.0 - smoothstep(-input.border_width - aa * 0.5, -input.border_width + aa * 0.5, distance);
        let border_a = clamp(1.0 - inner_mask, 0.0, 1.0) * input.border_color.a;
        surface_rgb = input.border_color.rgb * border_a + surface_rgb * (1.0 - border_a);
        surface_a = border_a + surface_a * (1.0 - border_a);
    }
    let alpha = surface_a * outer_mask;
    if alpha <= 0.001 {
        discard;
    }
    return vec4<f32>(surface_rgb * outer_mask, alpha);
}
