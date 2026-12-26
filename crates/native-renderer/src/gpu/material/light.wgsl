// Use broad sky radiance for rough surfaces. Keep disks out of the reflection term.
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
    let reflection = sky_color(reflect(-view,n),false)*rim*(1.0-m.rough)*0.26;
    return lit + (indirect*diffuse + reflection)*m.ao;
}

@fragment fn photo(v: Surface) -> Shaded {
    let n = v.normal;
    let eye = camera.eye.xyz;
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
    let id = v.flags & 31u;
    let leaf = id == 5u || id == 18u || id == 20u;
    if camera.wet_rain_grid_water.x > 0.0 && (v.flags & 255u) != 255u && n.y > 0.99 && !leaf {
        let damp = camera.wet_rain_grid_water.x * open_surface(v.ray);
        if damp > 0.0 {
            let pos = eye + v.ray;
            let basin = noise(pos * 1.16) + 0.18 * noise(pos * 5.3);
            let film = damp * smoothstep(0.98, 1.12, basin + damp * 0.30)
                * (1.0 - smoothstep(0.035, 0.11, length(abs(dx) + abs(dy))));
            m.albedo *= 1.0 - damp * (0.12 + 0.15 * basin);
            m.rough = mix(mix(m.rough, min(m.rough, 0.47), damp), 0.145, film);
            m.normal = normalize(mix(m.normal, n, film * 0.94));
        }
    }
    let ambient = camera.fill.xyz*(0.77+0.23*m.normal.y) * indirect(v.ray,n,camera.eye.xyz);
    let rgb = illuminate(m,normalize(-v.ray),normalize(camera.toward.xyz),camera.direct.xyz * sunlight(v.ray,n),ambient);
    let local_light = eye_light(v.ray, m.normal, ambient) * m.albedo * m.ao;
    var result = shaded(horizon(rgb + local_light, v.ray), ambient * m.albedo * (1. - m.metal) * m.ao);
    // Store inverse specular weight. Alpha-over drops the weight under transparent layers.
    let nv = clamp(dot(m.normal, normalize(-v.ray)),0.01,1.);
    let base = mix(m.f0, dot(m.albedo,vec3f(0.2126,0.7152,0.0722)),m.metal);
    let fresnel = mix(base,1.,pow(1.-nv,5.));
    let gloss = (1. - m.rough) * (1. - smoothstep(0.32,0.62,m.rough));
    result.diffuse.a = 1. - fresnel * gloss * m.ao;
    return result;
}
