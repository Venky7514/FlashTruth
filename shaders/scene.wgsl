struct Camera { phase: f32, aspect: f32, padding: vec2<f32> };
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var material_map: texture_2d<f32>;
@group(0) @binding(2) var material_sampler: sampler;
struct Vertex {
    @builtin(position) position: vec4<f32>, @location(0) normal: vec3<f32>,
    @location(1) world: vec3<f32>, @location(2) color: vec3<f32>,
    @location(3) @interpolate(flat) instance: u32, @location(4) uv: vec2<f32>
};
fn center_of(instance:u32)->vec3<f32> {return vec3((f32(instance%16u)-7.5)*2.3,(f32(instance/16u)-7.5)*2.3,0.0);}
@vertex fn vertex(@builtin(vertex_index) vertex_id: u32, @builtin(instance_index) instance: u32) -> Vertex {
    let corners = array<vec2<u32>,6>(vec2(0u,0u),vec2(1u,0u),vec2(0u,1u),vec2(0u,1u),vec2(1u,0u),vec2(1u,1u));
    let corner = corners[vertex_id % 6u];
    var world:vec3<f32>;var normal:vec3<f32>;var uv:vec2<f32>;
    if(instance<256u){
        let quad = vertex_id / 6u;
        uv=vec2(f32(quad%32u+corner.x)/32.0,f32(quad/32u+corner.y)/16.0);
        let theta=uv.x*6.2831853;let phi=uv.y*3.1415927;
        normal=vec3(sin(phi)*cos(theta),cos(phi),sin(phi)*sin(theta));
        world=center_of(instance)+normal*(0.75+0.12*sin(f32(instance)));
    }else{
        let i=f32(instance-256u);uv=vec2<f32>(corner);
        let center=vec3(sin(i*12.31+camera.phase*0.3)*19.0,cos(i*3.71+camera.phase*0.2)*19.0,-2.0-4.0*sin(i));
        world=center+vec3((uv-vec2(0.5))*0.1,0.0);normal=vec3(0.0,0.0,-1.0);
    }
    let angle=0.15*sin(camera.phase);
    let rotated=vec3(world.x*cos(angle)+world.z*sin(angle),world.y,-world.x*sin(angle)+world.z*cos(angle));
    let depth=rotated.z+34.0;
    var out:Vertex;out.position=vec4(rotated.x*1.7/camera.aspect,rotated.y*1.7,depth*0.995,depth);
    out.normal=normal;out.world=world;out.instance=instance;out.uv=uv;
    out.color=vec3(0.12+0.5*f32(instance%7u)/7.0,0.4,0.55+0.3*f32(instance%3u)/3.0);
    return out;
}
fn visibility(point:vec3<f32>,light:vec3<f32>,instance:u32)->f32 {
    let delta=light-point;let distance=length(delta);let direction=delta/distance;
    // All sphere centers lie on z=0, with radii <=0.87. Restrict candidates
    // to the ray segment inside that slab, then test every possible occluder.
    var lo=0.0;var hi=distance;
    if(abs(direction.z)>0.000001){let a=(-0.87-point.z)/direction.z;let b=(0.87-point.z)/direction.z;lo=max(lo,min(a,b));hi=min(hi,max(a,b));}
    else if(abs(point.z)>0.87){return 1.0;}
    if(hi<lo){return 1.0;}
    let a=point+direction*lo;let b=point+direction*hi;
    let lower=vec2<i32>(ceil((min(a.xy,b.xy)-vec2(0.87))/2.3+vec2(7.5)));
    let upper=vec2<i32>(floor((max(a.xy,b.xy)+vec2(0.87))/2.3+vec2(7.5)));
    for(var y=max(0,lower.y);y<=min(15,upper.y);y++){
      for(var x=max(0,lower.x);x<=min(15,upper.x);x++){
        let other=u32(y*16+x);if(other==instance){continue;}
        let oc=point-center_of(other);let projection=dot(oc,direction);
        let radius=0.75+0.12*sin(f32(other));let disc=projection*projection-dot(oc,oc)+radius*radius;
        if(disc>0.0){let hit=-projection-sqrt(disc);if(hit>0.001 && hit<distance){return 0.15;}}
      }
    }return 1.0;
}
@fragment fn fragment(in:Vertex)->@location(0) vec4<f32>{
    if(in.instance>=256u){if(length(in.uv-vec2(0.5))>0.5){discard;}return vec4(in.color*4.0,1.0);}
    let n=normalize(in.normal);let view=normalize(vec3(0.0,0.0,-34.0)-in.world);
    let tex=textureSample(material_map,material_sampler,in.uv*8.0).rgb;
    let albedo=in.color*tex;let roughness=0.22+0.5*f32(in.instance%5u)/5.0;let metal=0.65;
    let f0=mix(vec3(0.04),albedo,vec3(metal));let nv=max(dot(n,view),0.001);var color=albedo*0.035;
    for(var i=0u;i<4u;i++){
        let angle=f32(i)*1.5708+camera.phase;
        let position=vec3(cos(angle)*22.0,sin(angle)*22.0,-18.0);
        let light=normalize(position-in.world);let h=normalize(light+view);
        let nl=max(dot(n,light),0.0);let nh=max(dot(n,h),0.0);let hv=max(dot(h,view),0.0);
        let a=roughness*roughness;let a2=a*a;let denom=nh*nh*(a2-1.0)+1.0;
        let distribution=a2/(3.1415927*denom*denom);
        let k=(roughness+1.0)*(roughness+1.0)/8.0;
        let geometry=(nv/(nv*(1.0-k)+k))*(nl/(nl*(1.0-k)+k));
        let fresnel=f0+(vec3(1.0)-f0)*pow(1.0-hv,5.0);
        let specular=distribution*geometry*fresnel/max(4.0*nv*nl,0.001);
        let diffuse=(vec3(1.0)-fresnel)*(1.0-metal)*albedo/3.1415927;
        let distance2=dot(position-in.world,position-in.world);
        color+=(diffuse+specular)*nl*1200.0/distance2*visibility(in.world+n*0.01,position,in.instance);
    }
    return vec4(color,1.0);
}
