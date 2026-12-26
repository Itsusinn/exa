// Store the diffuse sky contribution separately so screen contacts never
// attenuate direct light, highlights or emissive surfaces.
struct Shaded {
    @location(0) color: vec4f,
    @location(1) diffuse: vec4f,
}

fn shaded(rgb: vec3f, diffuse: vec3f) -> Shaded {
    return Shaded(vec4f(rgb, 1.), vec4f(diffuse, 1.));
}

// Transparent surfaces attenuate the background in both attachments.
fn overlay(rgb: vec3f, opacity: f32) -> Shaded {
    return Shaded(vec4f(rgb, opacity), vec4f(0., 0., 0., opacity));
}

// A soft eye light reaches only visible nearby surfaces. Keep open daylight
// unchanged and exclude this local contribution from sky probes and screen AO.
fn eye_light(ray: vec3f, normal: vec3f, sky: vec3f) -> vec3f {
    let range = dot(ray, ray);
    if range >= 20.25 || sky.g >= 0.38 { return vec3f(0.); }
    let meters = sqrt(max(0.0001, range));
    let falloff = 1. - smoothstep(0.65, 4.5, meters);
    let shade = 1. - smoothstep(0.025, 0.38, sky.g);
    let facing = 0.34 + 0.66 * saturate(dot(normal, -ray) / meters);
    return vec3f(0.62, 0.55, 0.46) * (shade * facing * falloff);
}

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
@group(1) @binding(3) var diffuse_map:texture_3d<f32>;
@group(1) @binding(4) var diffuse_sampler:sampler;

fn indirect(ray:vec3f,normal:vec3f,eye:vec3f)->vec3f {
    let fade=shadows.parameters.w*(1.-smoothstep(16.,23.,length(ray)));
    if fade<=0. {return vec3f(1.);}
    // Shift into the adjacent air cell. Exclude solid taps and taper into
    // the direct-only hemisphere near the edge of the moving volume.
    let extent=vec3f(textureDimensions(diffuse_map));
    let uvw=(ray+fract(eye)+0.55*normal)/extent+0.5;
    let probe=textureSampleLevel(diffuse_map,diffuse_sampler,uvw,0.);
    if probe.a<0.001 {return vec3f(1.);}
    // A full-sphere average includes rays into the receiver itself. Recover
    // some of the exposed hemisphere in deep shade without tinting the light
    // or amplifying bright probes. Keep this gain out of the bounce history.
    let incoming = probe.rgb / probe.a;
    let shade = 1. - saturate(max(incoming.x, max(incoming.y, incoming.z)));
    return mix(vec3f(1.), incoming * (1. + shade * shade), fade);
}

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
