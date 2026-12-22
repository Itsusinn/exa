// Use one texel for each real terrain vertex, independent of occlusion and view direction.
struct Probe {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) fields: vec2u,
}

@vertex
fn point(@builtin(vertex_index) index: u32, @builtin(instance_index) start: u32,
         @location(5) pattern: u32, @location(6) flags: u32) -> Probe {
    let i = start + index;
    let pixel = vec2f(f32(i % 2048u), f32(i / 2048u)) + 0.5;
    let ndc = (pixel / 1024.0 - 1.0) * vec2f(1.0, -1.0);
    return Probe(vec4f(ndc, 0.5, 1.0), vec2u(pattern, flags));
}

@fragment
fn fields(p: Probe) -> @location(0) vec2u {
    return p.fields;
}
