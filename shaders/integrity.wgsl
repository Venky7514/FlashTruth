struct Parameters { base:u32, pattern:u32, padding:vec2<u32> };
@group(0) @binding(0) var<storage,read_write> memory:array<u32>;
@group(0) @binding(1) var<uniform> parameters:Parameters;
@compute @workgroup_size(256)
fn fill(@builtin(global_invocation_id) id:vec3<u32>){
 if(id.x<arrayLength(&memory)){memory[id.x]=((id.x+parameters.base)*1664525u+1013904223u)^parameters.pattern;}
}
