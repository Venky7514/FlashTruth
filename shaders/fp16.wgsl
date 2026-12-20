enable f16;
@group(0) @binding(0) var<storage, read> input_data: array<f32>;
@group(0) @binding(1) var<storage, read_write> output_data: array<f32>;
@compute @workgroup_size(256)
fn arithmetic(@builtin(global_invocation_id) id: vec3<u32>) {
    var x=f16(input_data[id.x]);
    for(var i=0u;i<128u;i++){x=x*f16(0.5)+f16(0.25);}
    output_data[id.x]=f32(x);
}
