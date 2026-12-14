struct CameraUniform {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    forward: vec4<f32>,
    light_key: vec4<f32>,
    light_rim: vec4<f32>,
    mode: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec3<f32>,
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = camera.view_proj * vec4<f32>(input.position, 1.0);
    output.world_position = input.position;
    output.world_normal = input.normal;
    output.color = input.color;
    return output;
}

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let len_sq = dot(v, v);
    if len_sq > 1e-12 {
        return v * inverseSqrt(len_sq);
    }
    return fallback;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    if camera.mode.x > 0.5 {
        let camera_depth = dot(input.world_position - camera.eye.xyz, camera.forward.xyz);
        let normalized = clamp(1.0 - ((camera_depth - 0.6) / 6.0), 0.0, 1.0);
        return vec4<f32>(normalized, normalized, normalized, 1.0);
    }
    let normal = safe_normalize(input.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let key_dir = normalize(camera.light_key.xyz);
    let rim_dir = normalize(camera.light_rim.xyz);
    let view_dir = safe_normalize(camera.eye.xyz - input.world_position, vec3<f32>(0.0, 0.0, 1.0));
    let half_vec = safe_normalize(key_dir + view_dir, normal);
    let diffuse = max(dot(normal, key_dir), 0.0);
    let rim = max(dot(normal, rim_dir), 0.0) * 0.34;
    let spec = pow(max(dot(normal, half_vec), 0.0), 24.0) * 0.14;
    let hemi = 0.24 + 0.10 * clamp(normal.y * 0.5 + 0.5, 0.0, 1.0);
    let lit = clamp(input.color * (hemi + diffuse * 0.68 + rim) + vec3<f32>(spec), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(lit, 1.0);
}
