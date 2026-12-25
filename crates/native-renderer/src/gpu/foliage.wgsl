// Local blade vertices share world-space wind, even across rotated instances.
struct Sprig {
    @builtin(position) clip: vec4f,
    // A thin blade can miss the pixel center. Extrapolating outside its
    // triangle can give negative light that cancels other samples at resolve.
    @location(0) @interpolate(perspective, centroid) color: vec3f,
    @location(1) @interpolate(perspective, centroid) direct: vec3f,
    @location(2) @interpolate(perspective, centroid) ray: vec3f,
    @location(3) @interpolate(perspective, centroid) normal: vec3f,
}

@vertex fn sprout(@location(0) local: vec3f, @location(1) normal: vec3f, @location(2) pigment: vec4f,
                  @location(3) anchor: vec4f, @location(4) variation: vec4f) -> Sprig {
    let v4 = enabled(128u);
    let crown = anchor.w < 0.0;
    let flexible = anchor.w != 0.0;
    let ray = leaf_ray(local, pigment.a, anchor, variation, camera.eye.xyz, camera.material.z, v4);
    let clip = camera.clip * vec4f(ray, 1.0);
    var n = normalize(turn_leaf(normal, variation.xy));
    var base = pigment.rgb * mix(vec3f(0.77, 0.87, 0.98), vec3f(1.19, 1.08, 0.83), variation.w);
    var back = select(vec3f(0.0), vec3f(0.38), flexible);
    if v4 && flexible {
        n = normalize(n + vec3f(0.0, select(0.24, 0.42, crown), 0.0));
        base *= select(1.08, 1.18, crown);
        back = vec3f(0.72, 0.78, 0.54);
    }
    let facing = dot(n, normalize(camera.toward.xyz));
    let direct = camera.direct.xyz * (vec3f(max(0.0, facing)) + back * max(0.0, -facing));
    let fill = camera.fill.xyz * (0.77 + 0.23 * n.y);
    return Sprig(clip, base * fill, base * direct, ray, select(-n,n,facing>=0.));
}

@fragment fn foliage(v: Sprig) -> Shaded {
    let ambient = v.color * indirect(v.ray,v.normal,camera.eye.xyz);
    return shaded(ambient + v.direct * sunlight(v.ray,v.normal), ambient);
}
