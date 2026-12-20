@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
struct Vertex{@builtin(position) position:vec4<f32>,@location(0) uv:vec2<f32>};
@vertex fn vertex(@builtin(vertex_index) i:u32)->Vertex{
    let positions=array<vec2<f32>,3>(vec2(-1.0,-1.0),vec2(3.0,-1.0),vec2(-1.0,3.0));
    var out:Vertex;out.position=vec4(positions[i],0.0,1.0);out.uv=positions[i]*vec2(0.5,-0.5)+vec2(0.5);return out;
}
@fragment fn fragment(in:Vertex)->@location(0) vec4<f32>{
    let texel=vec2(1.0)/vec2<f32>(textureDimensions(hdr));var color=textureSample(hdr,linear_sampler,in.uv).rgb;var bloom=vec3(0.0);
    for(var y=-1;y<=1;y++){for(var x=-1;x<=1;x++){let sample_color=textureSample(hdr,linear_sampler,in.uv+vec2(f32(x),f32(y))*texel*3.0).rgb;bloom+=max(sample_color-vec3(0.8),vec3(0.0));}}
    color+=bloom*0.04;let uv=in.uv-vec2(0.5);color*=1.0-0.25*dot(uv,uv);
    color=color/(color+vec3(1.0));return vec4(pow(color,vec3(0.4545)),1.0);
}
