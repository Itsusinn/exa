// Share Surface, camera, sky and output transforms with terrain.wgsl. Layers are plank, stone brick, grass and bark.
@group(1) @binding(0) var colors: texture_2d_array<f32>;
@group(1) @binding(1) var surfaces: texture_2d_array<f32>;
@group(1) @binding(2) var grains: texture_2d<f32>;
@group(1) @binding(3) var repeat_sampler: sampler;

fn enabled(bit: u32) -> bool {
    return (u32(camera.material.x) & bit) != 0u;
}

fn cell_hash(cell: vec3f) -> f32 {
    var p = fract(cell * 0.1031);
    p += vec3f(dot(p, p.yzx + vec3f(33.33)));
    return fract((p.x + p.y) * p.z);
}

fn noise(p: vec3f) -> f32 {
    let c = floor(p);
    let f = smoothstep(vec3f(0), vec3f(1), fract(p));
    let x = vec3f(1,0,0);
    let y = vec3f(0,1,0);
    let z = vec3f(0,0,1);
    let lo = mix(vec2f(cell_hash(c), cell_hash(c+y)), vec2f(cell_hash(c+x), cell_hash(c+x+y)), f.x);
    let hi = mix(vec2f(cell_hash(c+z), cell_hash(c+y+z)), vec2f(cell_hash(c+x+z), cell_hash(c+x+y+z)), f.x);
    let row = mix(lo, hi, f.z);
    return mix(row.x, row.y, f.y);
}

fn variation(p: vec3f) -> f32 {
    return 2.0 * mix(noise(p), noise(p*2.03 + vec3f(17.0)), 0.3) - 1.0;
}

// Project each face along positive XZ, ZY or XY to preserve mortar, horizontal wood and vertical bark.
// Positive OpenGL normal green points up the image, opposite to downward texture V.
struct Plane {
    uv: vec2f,
    dx: vec2f,
    dy: vec2f,
    u: vec3f,
    v: vec3f,
}

fn project_plane(p: vec3f, n: vec3f, dx: vec3f, dy: vec3f) -> Plane {
    let x = vec3f(1,0,0);
    let y = vec3f(0,1,0);
    let z = vec3f(0,0,1);
    if abs(n.y) > 0.5 { return Plane(p.xz, dx.xz, dy.xz, x, z); }
    if abs(n.x) > 0.5 { return Plane(p.zy, dx.zy, dy.zy, z, y); }
    return Plane(p.xy, dx.xy, dy.xy, x, y);
}

fn scaled(f: Plane, k: vec2f) -> Plane {
    return Plane(f.uv*k, f.dx*k, f.dy*k, f.u, f.v);
}

struct Texel {
    rgb: vec3f,
    nr: vec4f,
}

fn read_layer(f: Plane, layer: i32, offset: vec2f) -> Texel {
    let uv = f.uv + offset;
    return Texel(textureSampleGrad(colors, repeat_sampler, uv, layer, f.dx, f.dy).rgb,
                 textureSampleGrad(surfaces, repeat_sampler, uv, layer, f.dx, f.dy));
}

fn shift(i: f32) -> vec2f {
    return 8.0 * vec2f(cell_hash(vec3f(i,1,0)), cell_hash(vec3f(i,2,0)));
}

// Offset only sample coordinates. Take derivatives from the continuous projection and align colour, normal and roughness.
fn sample_layer(f: Plane, layer: i32, pos: vec3f, landscape: f32) -> Texel {
    if layer == 2 && enabled(2u) {
        let band = noise(pos*0.18)*8.0 + landscape*1.65;
        let a = read_layer(f, layer, shift(floor(band)));
        let b = read_layer(f, layer, shift(floor(band)+1.0));
        let t = smoothstep(0.2, 0.8, fract(band));
        return Texel(mix(a.rgb,b.rgb,t), mix(a.nr,b.nr,t));
    }
    return read_layer(f, layer, vec2f(0));
}

fn granular(f: Plane) -> vec3f {
    return textureSampleGrad(grains, repeat_sampler, f.uv, f.dx, f.dy).xyz;
}

fn mapped(f: Plane, n: vec3f, data: vec3f, strength: f32) -> vec3f {
    let tangent = data * 2.0 - vec3f(1);
    let xy = tangent.xy * strength;
    return normalize(f.u*xy.x - f.v*xy.y + n*mix(1.0, max(tangent.z,0.05), strength));
}

fn srgb_decode(c: vec3f) -> vec3f {
    return select(c/12.92, pow((c+vec3f(0.055))/1.055, vec3f(2.4)), c > vec3f(0.04045));
}

const luminance = vec3f(0.2126,0.7152,0.0722);

struct Finish {
    albedo: vec3f,
    normal: vec3f,
    rough: f32,
    metal: f32,
    f0: f32,
    ao: f32,
    direct_ao: f32,
}

// Compute dry surfaces. Weather can adjust Finish by orientation and exposure before lighting.
fn finish(v: Surface, f: Plane, face: Plane, pos: vec3f, footprint: f32) -> Finish {
    let n = v.normal;
    let p = v.pattern;
    let tag = v.flags & 255u;
    let id = tag & 31u;
    let marked = tag != 255u && enabled(128u);
    let soil = id == 1u || id == 2u;
    let rock = id == 3u || id == 10u || id == 15u || id == 16u;
    let leaf = id == 5u || id == 18u || id == 20u;
    let natural = marked && (soil || rock || leaf || id == 9u || id == 11u || id == 12u);
    let dist = length(v.ray);
    let size = length(abs(face.dx)+abs(face.dy));
    let close = select(0.0, (1.0-smoothstep(10.0,28.0,dist))*(1.0-smoothstep(0.025,0.075,size)), natural);
    let detail = 1.0 - smoothstep(0.20,0.50,footprint*1.35);
    let wood = p == 1u || p == 12u;
    let bark = p == 12u || (p == 1u && v.color.r < 0.5);
    let brick = p == 2u || p == 8u || p == 9u || p == 14u;
    let chest = p == 5u || p == 6u;
    let organic = p == 3u || p == 4u || p == 13u;
    let tint = srgb_decode(v.color);
    var a = tint;
    var relief = 0.65;
    var rough = 0.86;
    var metal = 0.0;
    var f0 = 0.04;
    var surface = vec3f(0.5,0.5,1.0);
    var coords = scaled(f, vec2f(0.4));
    var landscape = 0.0;
    if natural && enabled(2u) {
        landscape = variation(pos*0.085 + vec3f(4.3,9.2,1.7));
    }
    let broad_fade = 1.0-smoothstep(0.5,1.5,footprint*3.0);
    let fine_fade = 1.0-smoothstep(0.5,1.5,footprint*24.0);
    let world_uv = vec2f(dot(pos,f.u),dot(pos,f.v));
    let broad = cell_hash(vec3f(floor(world_uv*3.0),1));
    let grain = cell_hash(vec3f(floor(world_uv*24.0),2));
    if wood || chest || brick || organic {
        var layer = 0;
        if chest { coords = face; }
        if bark {
            layer = 3;
            coords = scaled(f, vec2f(0.65,0.4));
        }
        if brick {
            layer = 1;
            relief = 0.8;
        }
        if organic {
            layer = 2;
            relief = 0.45;
            if p != 13u { coords = scaled(f, vec2f(0.65)); }
        }
        let tex = sample_layer(coords, layer, pos, landscape);
        a = tex.rgb;
        surface = tex.nr.rgb;
        rough = tex.nr.a;
        let luma = dot(a, luminance);
        if chest {
            let uv = v.uv;
            let iron = abs(uv.x-0.5)>0.445 || abs(uv.y-0.5)>0.465
                || (p == 6u && abs(uv.x-0.5)<0.045 && abs(uv.y-0.69)<0.13);
            a *= 0.35 + 0.65*smoothstep(0.006,0.012,abs(uv.y-0.73));
            if iron {
                a = vec3f(0.09,0.1,0.1);
                metal = 0.78;
                rough = 0.46;
                relief = 0.0;
            }
        } else if p == 3u && v.color.r > v.color.g {
            a = luma * vec3f(0.75,0.53,0.35);
            if natural && soil && abs(n.y)<0.5 && (id == 1u || (tag & 64u)!=0u) {
                let roots = variation(vec3f(pos.x,floor(pos.y),pos.z)*3.2);
                let depth = select(0.095,0.29,id==1u)*(1.0+0.7*roots);
                let blur = 0.045 + size;
                let cover = smoothstep(-blur,blur,fract(pos.y)+depth-1.0);
                a = mix(a,tex.rgb*vec3f(0.91,1.09,0.78),cover*detail);
            }
        } else if p == 4u || p == 13u {
            if p == 4u { a *= vec3f(0.65,0.8,0.6); }
            else { a = tint*(0.6+luma*1.8); }
            if enabled(256u) {
                let near = (1.0-smoothstep(32.0,46.0,dist))*detail;
                let clump = smoothstep(0.28,0.72,noise(pos*4.3));
                let canopy = mix(vec3f(0.48,0.59,0.58),vec3f(1.21,1.12,0.89),clump);
                a *= mix(vec3f(1),canopy,near);
                relief += 0.24*near;
            }
        } else if p == 12u {
            a = tint*(0.55+luma*1.8);
            if v.color.r>0.7 {
                a *= 1.0-step(0.87,fract(f.uv.y*2.0))*step(0.4,broad)*0.72*fine_fade;
            }
        } else if brick && p != 2u {
            a = tint*(0.65+luma*1.4);
            if p == 9u { a *= 1.0+(broad-0.5)*0.7*broad_fade; }
            if p == 14u {
                let vein = mix(0.2475,step(0.67,broad)*mix(0.75,step(0.25,grain),fine_fade),broad_fade);
                a = mix(vec3f(0.18,0.19,0.18)*(0.65+luma),tint,vein);
                metal = vein*0.25;
            }
        }
    } else if p == 7u || p == 10u || p == 11u {
        var scale = 1.5;
        a *= 0.97+(grain-0.5)*0.3*fine_fade;
        relief = 0.55;
        if p == 10u {
            scale = 1.2;
            relief = 0.25;
            rough = 0.92;
            f0 = 0.018;
            a = tint*(0.97+(grain-0.5)*0.06*fine_fade);
        } else if p == 11u {
            scale = 0.5;
            relief = 0.15;
            rough = 0.22;
            f0 = 0.018;
            a = tint*(0.925+(broad-0.5)*0.15*broad_fade);
        }
        coords = scaled(f, vec2f(scale));
        surface = granular(coords);
    }

    if natural {
        a *= 1.0 + landscape*select(0.0,0.168,enabled(64u));
        let moss = rock && (id == 15u || (tag & 128u)!=0u);
        if leaf {
            a *= 1.0+0.2*close*(1.0-smoothstep(0.03,0.19,a.g));
        } else if moss || (tag & 32u)!=0u {
            let growth = variation(pos*1.85+vec3f(2.7,5.1,9.3))*detail;
            if moss {
                let cover = smoothstep(-0.32,0.42,growth+n.y*0.14);
                let grey = dot(a,luminance);
                if id == 15u { a = mix(vec3f(grey),a,0.32+0.68*cover); }
                a = mix(a,grey*vec3f(0.61,1.13,0.32),cover*0.78);
                rough = mix(rough,0.93,cover*0.65);
                relief *= 1.0-0.25*cover;
            }
            if (tag & 32u)!=0u {
                let height = select(fract(pos.y),step(0.0,n.y),abs(n.y)>0.5);
                let wet = 1.0-smoothstep(0.56,1.22,height-growth*0.42);
                a *= mix(vec3f(1),vec3f(0.67,0.72,0.76),wet);
                rough = mix(rough,0.39,wet*0.86);
            }
        }
    }
    if enabled(64u) && p != 0u && !chest {
        let varied = 0.08*variation(pos*0.65)*detail;
        a *= 1.0 + varied;
        rough += varied*0.3;
    }

    var normal = n;
    if enabled(1u) {
        normal = mapped(coords,n,surface,relief);
        if enabled(4u) && (wood || brick) {
            var rate = vec2f(0.75);
            if wood { rate = select(vec2f(0.10,1.8),vec2f(1.8,0.10),bark); }
            let micro = scaled(f,rate);
            let weight = 1.0-smoothstep(0.20,0.50,length(abs(micro.dx)+abs(micro.dy))*41.0);
            if weight > 0.0 {
                let sample_n = granular(micro);
                rough += dot(sample_n.xy-vec2f(0.5),vec2f(1))*select(0.018,0.014,wood)*weight;
                let fine = mapped(micro,n,sample_n,select(0.10,0.08,wood)*weight);
                let axis = cross(n,normal);
                let turn = cross(axis,fine);
                normal = normalize(fine + turn + cross(axis,turn)/max(1.0+dot(n,normal),0.0001));
            }
        }
    }

    let uv = face.uv;
    let b = smoothstep(vec2f(0),vec2f(1),uv);
    let bits = v.flags >> 8u;
    let counts = vec4f((vec4u(bits) >> vec4u(0,2,4,6)) & vec4u(3));
    let occ = mix(mix(counts.x,counts.y,b.x),mix(counts.w,counts.z,b.x),b.y);
    let ao = select(1.0, 1.0-0.85*occ*(0.18+close*0.022*(3.0-occ)),enabled(16u));
    let distances = vec4f(uv.y,1.0-uv.x,1.0-uv.y,uv.x);
    let exposed = (vec4u(v.flags >> 16u) & vec4u(1,2,4,8)) != vec4u(0);
    if enabled(8u) && (wood || brick) {
        let width = select(0.045,0.035,wood);
        let w = select(vec4f(0),vec4f(1)-smoothstep(vec4f(0),vec4f(width),distances),exposed);
        let edge = max(max(w.x,w.y),max(w.z,w.w))*(1.0-smoothstep(width*0.5,width*1.5,size));
        let stain = smoothstep(0.28,0.72,noise(pos*1.35+vec3f(7.3,19.1,3.7)));
        let wear = edge*stain*detail;
        let shelter = occ/3.0*(1.0-edge)*(0.25+0.75*stain)*detail;
        a *= 1.0 + wear*select(0.025,0.018,wood);
        rough += shelter*select(0.025,0.018,wood) - wear*select(0.035,0.025,wood);
    }
    if enabled(32u) {
        let width = 0.035*(1.0+0.32*close);
        let w = select(vec4f(0),vec4f(1)-smoothstep(vec4f(0),vec4f(width),distances),exposed)
              * (1.0-smoothstep(width,width*3.0,max(length(face.dx),length(face.dy))));
        let rounded = normalize(n + face.u*(w.y-w.w) + face.v*(w.z-w.x));
        rough -= 0.11*close*length(rounded-n);
        normal = normalize(normal + rounded - n);
    }
    return Finish(a,normal,rough,metal,f0,ao,mix(1.0,ao,0.2+0.12*close));
}
