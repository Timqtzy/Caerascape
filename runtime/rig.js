// Indexed puppet meshes, local bone transforms and sampled MDLA tracks.
window.readRig=async function(file,layers){
 const buf=await (await fetch(file)).arrayBuffer(),b=new DataView(buf),bytes=new Uint8Array(buf);
 const u=i=>b.getUint32(i,true),f=i=>b.getFloat32(i,true);
 const end=i=>{const j=bytes.indexOf(0,i);if(j<0)throw Error("unterminated MDL field");return j+1};
 const str=i=>new TextDecoder().decode(bytes.subarray(i,end(i)-1));
 const marker=key=>bytes.findIndex((n,i)=>n===77&&key.split("").every((c,k)=>c.charCodeAt(0)===bytes[i+k]));
 const old=str(0)==="MDLV0014",stride=old?52:80,offset=end(21)+(old?4:32);
 const count=u(offset)/stride,ip=offset+4+u(offset);
 if(!Number.isInteger(count)||count>65535)throw Error("unknown vertex layout");
 const triangles=new Uint16Array(buf.slice(ip+4,ip+4+u(ip)));
 const vertices=new Float32Array(count*4),rest=new Float32Array(count*2),bones=new Uint32Array(count*4),weights=new Float32Array(count*4);
 for(let j=0;j<count;j++){
 const k=j*4,i=offset+4+j*stride;
 rest[2*j]=f(i);rest[2*j+1]=f(i+4);
 vertices[k+2]=f(i+stride-8);vertices[k+3]=f(i+stride-4);
 for(let l=0;l<4;l++){bones[k+l]=u(i+stride-40+l*4);weights[k+l]=f(i+stride-24+l*4);}
 }
 const skeleton=[],tracks=[],sk=marker("MDLS"),an=marker("MDLA");
 const mul=([a,b,c,d,x,y],[e,g,h,j,u,v])=>[a*e+c*g,b*e+d*g,a*h+c*j,b*h+d*j,a*u+c*v+x,b*u+d*v+y];
 const inv=([a,b,c,d,x,y])=>{const q=a*d-b*c;return [d/q,-b/q,-c/q,a/q,(c*y-d*x)/q,(b*x-a*y)/q]};
 let i=sk+17;
 for(let j=0;j<u(sk+13);j++){
 i=end(i);const parent=b.getInt32(i+4,true);i+=12;
 const local=[f(i),f(i+4),f(i+16),f(i+20),f(i+48),f(i+52)];
 const world=parent<0?local:mul(skeleton[parent].world,local);
 skeleton.push({parent,local,world,bind:inv(world)});
 i=end(i+64);
 }
 for(const l of layers||[]){
 if(l.visible===false||l.visible?.value===false)continue;
 for(let p=an+17;p<bytes.length-24;p++){
 if(u(p)!==l.animation||u(p+4)!==0)continue;
 const mode=str(end(p+8));let k=end(end(p+8));
 const fps=f(k),n=u(k+4),channels=u(k+12);
 if(channels!==skeleton.length||fps<=0||n>20000)continue;
 k+=16;const offsets=[];
 for(let c=0;c<channels;c++){
 const len=u(k+4);offsets.push([k+8,len/36]);k+=8+len;
 }
 tracks.push({mode,fps,n,offsets,offset:l.visible?.scriptproperties?.percentage??0,weight:l.blend?.value??l.blend??1,rate:l.rate?.value??l.rate??1});break;
 }}
 console.log("Rig",file,tracks.length+"/"+layers.length,"tracks",skeleton.length,"bones");
 function pose(time){
 const transforms=skeleton.map(({local:[a,b,c,d,x,y]})=>[x,y,Math.atan2(b,a),Math.hypot(a,b),Math.hypot(c,d)]);
 for(const tr of tracks){
 let tick=time*tr.fps*tr.rate+tr.n*tr.offset;
 if(tr.mode==="mirror")tick=tr.n-Math.abs(tick%(2*tr.n)-tr.n);
 else tick=tr.mode==="loop"?tick%tr.n:Math.min(tick,tr.n);
 tr.offsets.forEach(([at,len],j)=>{
 if(!len)return;
 const frame=Math.min(len-1,tick),base=at+36*Math.floor(frame),next=Math.min(at+(len-1)*36,base+36);
 const read=off=>f(base+off)+(f(next+off)-f(base+off))*(frame%1);
 const v=transforms[j],mat=skeleton[j].local;
 v[0]+=(read(0)-mat[4])*tr.weight;v[1]+=(read(4)-mat[5])*tr.weight;
 v[2]+=(read(20)-Math.atan2(mat[1],mat[0]))*tr.weight;
 v[3]+=(read(24)-Math.hypot(mat[0],mat[1]))*tr.weight;v[4]+=(read(28)-Math.hypot(mat[2],mat[3]))*tr.weight;
 });
 }
 const worlds=[],mats=[];
 transforms.forEach(([x,y,r,sx,sy],j)=>{
 const c=Math.cos(r),s=Math.sin(r),bone=skeleton[j],local=[sx*c,sx*s,-sy*s,sy*c,x,y];
 const world=bone.parent<0?local:mul(worlds[bone.parent],local);
 worlds.push(world);mats.push(mul(world,bone.bind));
 });
 for(let j=0;j<count;j++){
 const k=j*4,x=rest[2*j],y=rest[2*j+1];let tx=0,ty=0,total=0;
 for(let l=0;l<4;l++){
 const w=weights[k+l],m=mats[bones[k+l]];if(!w||!m)continue;
 tx+=w*(m[0]*x+m[2]*y+m[4]);ty+=w*(m[1]*x+m[3]*y+m[5]);total+=w;
 }
 vertices[k]=total?tx/total:x;vertices[k+1]=total?ty/total:y;
 }
 return vertices;
 }
 return {pose,triangles,tracks:tracks.length};
};
