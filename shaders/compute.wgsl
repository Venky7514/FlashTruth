@group(0) @binding(0) var<storage, read> input_data: array<f32>;
@group(0) @binding(1) var<storage, read_write> output_data: array<f32>;
var<workgroup> partial: array<f32, 256>;
@compute @workgroup_size(256)
fn arithmetic(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    var x = input_data[i];
    for (var k = 0u; k < 128u; k++) { x = x * 0.9999 + 0.0001; }
    output_data[i] = x;
}
@compute @workgroup_size(256)
fn bandwidth(@builtin(global_invocation_id) id: vec3<u32>) { output_data[id.x] = input_data[id.x]; }
@compute @workgroup_size(256)
fn reduction(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_id) local: vec3<u32>, @builtin(workgroup_id) group: vec3<u32>) {
    partial[local.x] = input_data[id.x];
    workgroupBarrier();
    for (var stride = 128u; stride > 0u; stride = stride / 2u) {
        if (local.x < stride) { partial[local.x] += partial[local.x + stride]; }
        workgroupBarrier();
    }
    if (local.x == 0u) { output_data[group.x] = partial[0]; }
}
@compute @workgroup_size(256)
fn matrix(@builtin(global_invocation_id) id: vec3<u32>) {
    let row=id.x/128u;
    let col=id.x%128u;
    var sum=0.0;
    for (var k=0u;k<128u;k++) {sum+=input_data[row*128u+k]*input_data[k*128u+col];}
    output_data[id.x]=sum;
}
