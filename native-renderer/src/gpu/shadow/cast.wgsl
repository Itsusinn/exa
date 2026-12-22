struct LightView {
    clip: mat4x4f,
    eye: vec4f,
}
@group(0) @binding(0) var<uniform> light_view: LightView;

@vertex fn terrain(@location(0) p:vec3f)->@builtin(position) vec4f {
    return light_view.clip * vec4f(p-light_view.eye.xyz,1.);
}

@vertex fn machine(@location(0) p:vec3f, @location(2) origin:vec4f, @location(3) offset:vec4f,
                   @location(4) x:vec4f, @location(5) y:vec4f, @location(6) z:vec4f)->@builtin(position) vec4f {
    let local=offset.xyz+mat3x3f(x.xyz,y.xyz,z.xyz)*p;
    return light_view.clip * vec4f((origin.xyz-light_view.eye.xyz)+local,1.);
}
