// Light dry surfaces with current sky and fixed sun. Dynamic sunlight and shadows can replace direct light and GI can replace ambient diffuse.
fn illuminate(m: Finish, view: vec3f, light: vec3f, direct: vec3f, indirect: vec3f) -> vec3f {
    let n = m.normal;
    let h = (view + light) * inverseSqrt(max(1e-8, dot(view+light,view+light)));
    let nl = clamp(dot(n,light),0.0,1.0);
    let nv = clamp(dot(n,view),0.01,1.0);
    let nh = clamp(dot(n,h),0.0,1.0);
    let vh = clamp(dot(view,h),0.0,1.0);
    let f0 = mix(vec3f(m.f0),m.albedo,m.metal);
    let fresnel = mix(f0,vec3f(1),pow(1.0-vh,5.0));
    let alpha = m.rough*m.rough;
    let a2 = alpha*alpha;
    let d = nh*nh*(a2-1.0)+1.0;
    let distribution = a2/(3.141593*d*d);
    let visibility = 0.5/max(0.001,
        nl*sqrt(nv*nv*(1.0-a2)+a2) + nv*sqrt(nl*nl*(1.0-a2)+a2));
    let gloss = fresnel*distribution*visibility;
    let diffuse = m.albedo*(1.0-m.metal);
    let lit = direct*nl*m.direct_ao*(diffuse*(vec3f(1)-fresnel) + gloss);
    let rim = mix(f0,vec3f(1),pow(1.0-nv,5.0));
    let reflection = sky_color(reflect(-view,n))*rim*(1.0-m.rough)*0.26;
    return lit + (indirect*diffuse + reflection)*m.ao;
}

@fragment fn photo(v: Surface) -> @location(0) vec4f {
    let n = v.normal;
    let eye = camera.eye_srgb.xyz;
    // Preserve texel precision near the eye. All texture frequencies repeat an integer number of times per 20 m.
    let local = v.ray + (eye - floor(eye/20.0)*20.0);
    let dx = dpdx(v.ray);
    let dy = dpdy(v.ray);
    let plane = project_plane(local,n,dx,dy);
    // Use the six client::mesh::block_face UV orientations for exposed edges and crates.
    let u = vec3f(-n.z,0,n.x-n.y);
    let b = vec3f(abs(n.y),1.0-abs(n.y),0);
    let face = Plane(v.uv,dpdx(v.uv),dpdy(v.uv),u,b);
    var m = finish(v,plane,face,v.ray+eye,length(abs(dx)+abs(dy)));
    // Measure normal variance in uniform control flow to reduce distant specular shimmer.
    let nx = dpdx(m.normal);
    let ny = dpdy(m.normal);
    let variance = min(dot(nx,nx)+dot(ny,ny),0.18);
    m.rough = clamp(sqrt(m.rough*m.rough+variance),select(0.32,0.18,v.pattern==11u),0.98);
    let ambient = vec3f(0.54,0.63,0.76)*(0.77+0.23*m.normal.y);
    let rgb = illuminate(m,normalize(-v.ray),normalize(sun),vec3f(1.0,0.90,0.75),ambient);
    return vec4f(display(horizon(rgb, v.ray)),1);
}
