struct Point { p:vec3f, start:u32 }
struct Palette { matrices:array<mat4x4f,CAP>, rotations:array<vec4f,CAP>, index:u32 }
struct Peak { value:vec4f, pose:vec4u }
@group(0) @binding(0) var<storage,read> points:array<Point>;
@group(0) @binding(1) var<storage,read> weights:array<vec2u>;
@group(0) @binding(2) var<storage,read> faces:array<u32>;
@group(0) @binding(3) var<storage,read> joints:Palette;
@group(0) @binding(4) var<storage,read_write> moved:array<vec4f>;
@group(0) @binding(5) var<storage,read_write> peaks:array<Peak>;
@compute @workgroup_size(128)
fn deform(@builtin(global_invocation_id) gid:vec3u){
 let i=gid.x;
 if i>=arrayLength(&moved){return;}
 let p=points[i].p;
 var real=vec4f(0); var dual=vec4f(0); var linear=vec4f(0);
 for(var j=points[i].start;j<points[i+1u].start;j++){
  let pair=weights[j];let w=bitcast<f32>(pair.y);let q=joints.rotations[pair.x];
  let x=(joints.matrices[pair.x]*vec4f(p,1)).xyz;
  let s=select(w,-w,dot(real,q)<0.0);
  real+=s*q;dual+=s*vec4f(x*q.w+cross(x,q.xyz),-dot(x,q.xyz));linear+=w*vec4f(x,1);
 }
 let norm=dot(real,real);var result=p;
 if norm>=1e-12 {result=(real.w*dual.xyz-dual.w*real.xyz+cross(real.xyz,dual.xyz))/norm;}
 else if linear.w>1e-6 {result=linear.xyz/linear.w;}
 moved[i]=vec4f(result,1);
}
fn measures(a:vec3f,b:vec3f,c:vec3f)->vec4f{return vec4f(distance(a,b),distance(b,c),distance(c,a),length(cross(b-a,c-a)));}
@compute @workgroup_size(128)
fn assess(@builtin(global_invocation_id) gid:vec3u){
 let i=gid.x;if i>=arrayLength(&peaks){return;}
 let a=faces[i*3u];let b=faces[i*3u+1u];let c=faces[i*3u+2u];
 let r=measures(moved[a].xyz,moved[b].xyz,moved[c].xyz)/measures(points[a].p,points[b].p,points[c].p);
 let v=vec4f(max(max(r.x,r.y),r.z),1.0/max(1e-6,min(min(r.x,r.y),r.z)),r.w,1.0/max(1e-6,r.w));
 let old=peaks[i];peaks[i]=Peak(max(old.value,v),select(old.pose,vec4u(joints.index),v>old.value));
}
