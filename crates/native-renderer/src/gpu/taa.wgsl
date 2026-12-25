// Gather only history taps that agree with the reprojected opaque surface.
struct Motion {
    previous_from_current: mat4x4f,
    blend: vec4f,
}
@group(0) @binding(0) var<uniform> motion: Motion;
@group(0) @binding(1) var current: texture_2d<f32>;
@group(0) @binding(2) var depth: texture_depth_2d;
@group(0) @binding(3) var history: texture_2d<f32>;
@group(0) @binding(4) var previous_depth: texture_depth_2d;

@vertex fn screen(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(i&1u),f32(i>>1u))*4.0-1.0,0.0,1.0);
}

fn accumulate(p: vec2i, z: f32, now: vec3f) -> vec3f {
    if motion.blend.x == 0.0 { return now; }
    let extent = vec2i(textureDimensions(current));
    let size = vec2f(extent);
    let uv = (vec2f(p)+0.5)/size;
    let clip = vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), z, 1.);
    let prev = motion.previous_from_current * clip;
    if prev.w <= 0.0 || prev.z > prev.w { return now; }
    let old_uv = (prev.xy / prev.w) * vec2f(0.5, -0.5) + 0.5;
    if any(old_uv < vec2f(0.)) || any(old_uv >= vec2f(1.)) { return now; }

    let xy = old_uv * size - 0.5;
    let base = vec2i(floor(xy));
    let part = fract(xy);
    let expected = prev.z / prev.w;
    var old = vec3f(0.);
    var weight = 0.0;
    for (var y=0; y<2; y++) {
        for (var x=0; x<2; x++) {
            let q = base + vec2i(x,y);
            if all(q >= vec2i(0)) && all(q < extent) {
                let read_z = textureLoad(previous_depth,q,0);
                if abs(read_z-expected) <= max(read_z, expected) * 0.025 {
                    let factor = select(1.0-part,part,vec2i(x,y)==vec2i(1));
                    let tap = factor.x * factor.y;
                    old += tap * textureLoad(history,q,0).rgb;
                    weight += tap;
                }
            }
        }
    }
    if weight < 0.01 { return now; }
    old /= weight;

    // Clamp ghosts from moving objects for which camera motion alone is insufficient.
    var low = now;
    var high = now;
    for (var y=-1; y<=1; y++) {
        for (var x=-1; x<=1; x++) {
            let q = clamp(p+vec2i(x,y),vec2i(0),extent-1);
            let sample_color = textureLoad(current,q,0).rgb;
            low = min(low, sample_color);
            high = max(high, sample_color);
        }
    }
    let bounded = clamp(old,low,high);
    let motion_px = length((uv-old_uv)*size);
    let trust = 1.0 - 0.55*smoothstep(0.5,16.,motion_px);
    return mix(now,bounded,motion.blend.x*weight*trust);
}

struct Resolved {
    @location(0) screen_color: vec4f,
    @location(1) history_color: vec4f,
    @builtin(frag_depth) history_depth: f32,
}

@fragment fn resolve(@builtin(position) position:vec4f) -> Resolved {
    let p = vec2i(position.xy);
    let z = textureLoad(depth,p,0);
    let now = textureLoad(current,p,0);
    let result = vec4f(accumulate(p,z,now.rgb), now.a);
    return Resolved(result,result,z);
}
