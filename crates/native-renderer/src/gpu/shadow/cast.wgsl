struct LightView {
    clip: mat4x4f,
    eye: vec4f,
    wind: vec4f,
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

@vertex fn actor(@location(0) point:vec3f, @location(3) a:vec4f, @location(4) b:vec4f,
                 @location(5) c:vec4f)->@builtin(position) vec4f {
    let vertex = vec4f(point,1.);
    let relative = vec3f(dot(a,vertex),dot(b,vertex),dot(c,vertex));
    return light_view.clip * vec4f(relative,1.);
}

@vertex fn leaves(@location(0) local:vec3f, @location(2) pigment:vec4f,
                  @location(3) anchor:vec4f, @location(4) variation:vec4f)->@builtin(position) vec4f {
    let ray = leaf_ray(local, pigment.a, anchor, variation, light_view.eye.xyz, light_view.wind.x, light_view.wind.y > 0.);
    return light_view.clip * vec4f(ray, 1.);
}

@group(1) @binding(0) var<uniform> params: Parameters;

@vertex fn item(@location(0) p:vec3f, @location(1) n:vec3f, @location(5) origin:vec3f,
                @location(6) identity:vec2u)->@builtin(position) vec4f {
    let pose = place_item(p,n,origin,identity);
    return light_view.clip * vec4f(pose.ray,1.);
}
