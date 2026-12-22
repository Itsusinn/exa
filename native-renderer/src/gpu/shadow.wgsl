// Positions and normals are in world axes, relative to the current camera.
struct Shadows {
    clip: array<mat4x4f,4>,
    radius: vec4f,
    pitch: vec4f,
    parameters: vec4f,
}
@group(1) @binding(0) var<uniform> shadows: Shadows;
@group(1) @binding(1) var shadow_map: texture_depth_2d_array;
@group(1) @binding(2) var shadow_filter: sampler_comparison;

fn shadow_tap(i:u32, ray:vec3f, normal:vec3f)->f32 {
    let offset = normal * shadows.pitch[i] * 1.45;
    let clip = shadows.clip[i] * vec4f(ray + offset,1.);
    let uv = clip.xy * vec2f(0.5,-0.5) + 0.5;
    let z = clip.z + (0.25 * shadows.pitch[i]) / (2. * (shadows.radius[i] + 160.));
    // Compare four bilinear footprints. The reverse depth test returns one in direct light.
    let step = shadows.parameters.z * 0.5;
    var result = 0.;
    for (var y=-1; y<=1; y+=2) {
        for (var x=-1; x<=1; x+=2) {
            let p = uv + vec2f(f32(x),f32(y))*step;
            result += textureSampleCompareLevel(shadow_map,shadow_filter,p,i32(i),z);
        }
    }
    return result * 0.25;
}

fn sunlight(ray:vec3f, normal:vec3f)->f32 {
    let distance_m = length(ray);
    if distance_m >= shadows.parameters.x { return 1.; }
    let count = u32(shadows.parameters.y);
    for (var i=0u;i<count;i++) {
        let radius = shadows.radius[i];
        if distance_m < radius {
            let visibility = shadow_tap(i,ray,normal);
            let fade = smoothstep(0.9*radius,radius,distance_m);
            if fade <= 0. { return visibility; }
            if i+1u==count { return mix(visibility,1.,fade); }
            return mix(visibility,shadow_tap(i+1u,ray,normal),fade);
        }
    }
    return 1.;
}
