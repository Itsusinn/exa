// Local voxel radiance probes. One sample per cubic metre, at voxel centres.
struct Camera {
    center_phase: vec4f,
    shift_age: vec4f,
    toward: vec4f,
    direct: vec4f,
    fill: vec4f,
}
struct Pages {
    origins: array<vec4i,512>,
    words: array<u32>,
}
@group(0) @binding(0) var<uniform> camera:Camera;
@group(0) @binding(1) var<storage,read> grid:Pages;
@group(0) @binding(2) var history:texture_3d<f32>;
@group(0) @binding(3) var output_map:texture_storage_3d<rgba16float,write>;

fn voxel(p:vec3i)->u32 {
    let address = bitcast<vec3u>(p);
    let q = (address >> vec3u(4)) & vec3u(7);
    let index = q.x + 8u*(q.z + 8u*q.y);
    let offset = address & vec3u(15);
    if any(grid.origins[index] != vec4i(p-vec3i(offset),1)) {return 255u;}
    let cell = offset.x + 16u*(offset.z+16u*offset.y);
    let word = grid.words[index*1024u + cell/4u];
    return (word >> ((cell%4u)*8u)) & 255u;
}

// Approximate diffuse reflectance by material family. Water transmits light.
fn albedo(kind:u32)->vec3f {
    switch kind {
        case 1u,5u,15u,18u,20u: {return vec3f(0.16,0.31,0.08);}
        case 2u,12u: {return vec3f(0.29,0.16,0.085);}
        case 3u,11u: {return vec3f(0.32,0.32,0.30);}
        case 9u,10u: {return vec3f(0.59,0.45,0.25);}
        case 13u,14u: {return vec3f(0.73,0.81,0.89);}
        case 16u,21u: {return vec3f(0.11,0.12,0.13);}
        default: {return vec3f(0.36,0.23,0.13);}
    }
}
fn solid(kind:u32)->bool {
    return kind!=0u && kind!=6u && kind!=255u;
}

struct Hit {
    kind:u32,
    normal:vec3f,
    adjacent:vec3i,
}

// Traverse voxel faces in increasing ray distance, including thin roofs.
fn trace(origin:vec3i, dir:vec3f)->Hit {
    var p=origin;
    let step_dir=vec3i(sign(dir));
    let stride=vec3f(1.)/max(abs(dir),vec3f(0.00001));
    var crossing=stride*0.5;
    for(var i=0;i<24;i++){
        let axis=select(2,select(1,0,crossing.x<=crossing.y),min(crossing.x,crossing.y)<=crossing.z);
        if crossing[axis]>16. { break; }
        let prev=p;
        p[axis]+=step_dir[axis];
        crossing[axis]+=stride[axis];
        let kind=voxel(p);
        if kind==255u {break;}
        if solid(kind) {return Hit(kind,vec3f(prev-p),prev);}
    }
    return Hit(0u,vec3f(0.),p);
}

fn previous(cell:vec3i)->vec4f {
    let pos=cell+vec3i(camera.shift_age.xyz);
    if camera.shift_age.w<0.5 || any(pos<vec3i(0)) || any(pos>=vec3i(textureDimensions(history))) {
        return vec4f(0.);
    }
    let probe=textureLoad(history,pos,0);
    return vec4f(probe.rgb/max(probe.a,0.00001),probe.a*15.);
}

fn radiance(origin:vec3i, cell:vec3i, dir:vec3f)->vec3f {
    let hit=trace(origin,dir);
    if hit.kind==0u {return vec3f(mix(0.13,1.,smoothstep(-0.18,0.22,dir.y)));}
    let sun=normalize(camera.toward.xyz);
    var cosine=max(0.,dot(sun,hit.normal));
    if cosine>0. && trace(hit.adjacent,sun).kind!=0u {cosine=0.;}
    let ratio=min(vec3f(3.),camera.direct.xyz/max(vec3f(0.04),camera.fill.xyz));
    let prev=previous(cell+(hit.adjacent-origin));
    let diffuse=select(vec3f(0.5),prev.rgb,prev.a>0.);
    return albedo(hit.kind)*(ratio*cosine+0.4*diffuse);
}

@compute @workgroup_size(4,4,4)
fn integrate(@builtin(global_invocation_id) id:vec3u) {
    let cell=vec3i(id);
    let origin=vec3i(camera.center_phase.xyz)+cell-vec3i(textureDimensions(output_map))/2;
    let kind=voxel(origin);
    if kind==255u || solid(kind) {
        textureStore(output_map,cell,vec4f(0.));
        return;
    }

    // Two stratified antipodal pairs per frame. Vary azimuth spatially,
    // with the same sequence for a given world cell after camera motion.
    let hash=bitcast<vec3u>(origin);
    let phase=f32((hash.x*1973u+hash.y*9277u+hash.z*26699u)&1023u)*(6.2831853/1024.);
    var sample_sum=vec3f(0.);
    for(var i=0;i<2;i++){
        let seq=camera.center_phase.w+16.*f32(i);
        let y=(f32((u32(seq)*13u)%32u)+0.5)/32.;
        let theta=phase+2.3999632*seq;
        let d=vec3f(cos(theta)*sqrt(1.-y*y),y,sin(theta)*sqrt(1.-y*y));
        sample_sum+=radiance(origin,cell,d)+radiance(origin,cell,-d);
    }
    let old=previous(cell);
    let estimate=clamp(sample_sum*0.25,vec3f(0.065),vec3f(1.35));
    let weight=old.a/(old.a+1.);
    // Premultiply confidence to ignore solid voxels during trilinear sampling.
    let confidence=min(1.,(old.a+1.)/15.);
    textureStore(output_map,cell,vec4f(mix(estimate,old.rgb,weight)*confidence,confidence));
}
