// WebGL2 adapter for the GLSL materials carried in this collection.
window.effects=function(gl,files){
 const C=gl,report={compiled:0,skipped:0},cache=new Map(),textures=new Map(),pool=new Map();
 const val=v=>v?.value??v;
 const numbers=x=>Array.isArray(x)?x:String(val(x)??0).split(/[ ,]+/).map(Number);
 const ident=new Float32Array([1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]);
 const common="precision highp float;\nprecision highp int;\n#define mul(v,m) ((m)*(v))\n#define M_PI 3.14159265\n#define M_PI_2 6.28318531\n#define CAST2 vec2\n#define CAST3 vec3\n#define CAST4 vec4\n#define frac fract\n#define lerp mix\n#define texSample2D texture\n#define texSample2DLod textureLod\n#define atan2 atan\n#define saturate(x) clamp(x,0.0,1.0)\nvec2 rotateVec2(vec2 v,float a){float c=cos(a),s=sin(a);return mat2(c,s,-s,c)*v;}\nfloat luma(vec3 c){return dot(c,vec3(.299,.587,.114));}\nvec3 ApplyBlending(int mode,vec3 a,vec3 b,float k){\n vec3 c=b;\n if(mode==1||mode==31)c=a+b;else if(mode==2)c=a-b;else if(mode==3)c=a*b;else if(mode==4||mode==32)c=a+b-a*b;\n return mix(a,c,k);\n}\n#define blur3a(p,d) (texture(g_Texture0,p)*0.5+0.25*(texture(g_Texture0,(p)+(d))+texture(g_Texture0,(p)-(d))))\n#define blur7a(p,d) (0.4*blur3a(p,d)+0.3*(blur3a((p)+1.7*(d),d)+blur3a((p)-1.7*(d),d)))\n#define blur13a(p,d) (0.6*blur7a(p,d)+0.2*(blur7a((p)+3.2*(d),d)+blur7a((p)-3.2*(d),d)))\n";
 function program(vs,fs,flags={}){
 if(fs.includes("varying vec2 v_TexCoord;")&&vs.includes("v_TexCoord.xy = a_TexCoord;")){
 vs=vs.replace("varying vec4 v_TexCoord;","varying vec2 v_TexCoord;");
 }
 flags={...flags};
 for(const m of (vs+"\n"+fs).matchAll(/^\s*#(?:if|elif)\s+(.+)/gm)){
 for(const key of m[1].match(/\b[A-Z_][A-Z_0-9]*\b/g)||[])if(!(vs+fs).includes("#define "+key+" "))flags[key]??=0;
 }
 const defs=Object.entries(flags).filter(([k])=>/^[A-Z_0-9]+$/.test(k)).map(([k,v])=>"#define "+k+" "+(Number(v)|0)).join("\n")+"\n";
 const id=vs+fs+defs;if(cache.has(id))return cache.get(id);
 const p=gl.createProgram();
 for(const [isVert,code] of [[true,vs],[false,fs]]){
 const sh=gl.createShader(isVert?gl.VERTEX_SHADER:gl.FRAGMENT_SHADER);
 const source=code.replace(/^\s*#include.*$/gm,"").replace(/\battribute\b/g,"in").replace(/\bvarying\b/g,isVert?"out":"in").replace(/gl_FragColor/g,"outputColor")
 .replace(/\btexture2D\b/g,"texture").replace(/\bsample\b/g,"sampleResult")
 .replace(/sampleCount\s*-\s*1(?:\.0)?\s*;/g,"float(sampleCount) - 1.0;").replace(/\bi\s*\/\s*sampleDrop/g,"float(i) / sampleDrop")
 .replace(/\/ g_Texture0Resolution\)/g,"/ g_Texture0Resolution.xy)").replace(/const float FEATHER\s*=\s*u_Feather\s*\*\s*0.5;/g,"#define FEATHER (u_Feather * 0.5)\n")
 .replace(/\btexture\b(?=\s*;)/g,"texName")
 .replace(/\bQUALITY \+ 1(?:\.0)?\b/g,"float(QUALITY) + 1.0")
 .replace(/\* RESOLUTION;/g,"* float(RESOLUTION);")
 .replace("uint barFreq1 = frequency","int barFreq1 = int(frequency)")
 .replace("uint barFreq2","int barFreq2")
 .replace(/\*= (is(?:Left|Right)Channel);/g,"*= float($1);")
 .replace("int i = u_MinFreqRange; i < u_MaxFreqRange","int i = int(u_MinFreqRange); i < int(u_MaxFreqRange)")
 .replace(/max\(0(?:\.0)?,\s*albedo.rgb\)/g,"max(vec3(0.0), albedo.rgb)")
 .replace("(depth < blurPreciseLimit)","float(depth < blurPreciseLimit)")
 .replace(/kernel \+ kernel \+ 2(?:\.0)?/g,"float(kernel + kernel) + 2.0")
 .replace(/\bluma\b/g,code.includes("float luma(")?"projectLuma":"luma");
 const helpers = "#define greyscale luma\nvec3 hsv2rgb(vec3 c){vec3 p=abs(fract(c.xxx+vec3(0.,2./3.,1./3.))*6.-3.);return c.z*mix(vec3(1.),clamp(p-1.,0.,1.),c.y);}\n";
 let lines=("#version 300 es\n"+common+helpers+defs+(isVert?"":"out vec4 outputColor;\n")+source).replace(/\r/g,"").split("\n");
 // Desktop GLSL permits several implicit numeric promotions forbidden by GLSL ES.
 for(let tries=0;tries<4;tries++){
 gl.shaderSource(sh,lines.join("\n"));gl.compileShader(sh);
 if(gl.getShaderParameter(sh,gl.COMPILE_STATUS))break;
 const log=gl.getShaderInfoLog(sh),ix=new Set([...log.matchAll(/ERROR: 0:(\d+):/g)].map(m=>+m[1]-1));
 if(tries===3)throw Error(log.slice(0,230)+" "+[...ix].map(i=>lines[i]).join(" | ").slice(0,220));
 for(const i of ix)if(lines[i]&&!lines[i].trim().startsWith("#"))lines[i]=lines[i].replace(/(?<![\w.\[])(\d+)(?![\w.\]])/g,"$1.0");
 }
 gl.attachShader(p,sh);gl.deleteShader(sh);
 }
 gl.bindAttribLocation(p,0,"a_Position");gl.bindAttribLocation(p,1,"a_TexCoord");
 gl.linkProgram(p);if(!gl.getProgramParameter(p,gl.LINK_STATUS))throw Error(gl.getProgramInfoLog(p));
 const uniforms=[];
 for(let i=0;i<gl.getProgramParameter(p,gl.ACTIVE_UNIFORMS);i++){const m=gl.getActiveUniform(p,i);uniforms.push([m.name,m.type,gl.getUniformLocation(p,m.name),m.size]);}
 const obj={p,uniforms};cache.set(id,obj);return obj;
 }
 function texture(w,h,image,repeat=false){
 const tex=gl.createTexture();gl.bindTexture(gl.TEXTURE_2D,tex);
 for(const filter of [gl.TEXTURE_MIN_FILTER,gl.TEXTURE_MAG_FILTER])gl.texParameteri(gl.TEXTURE_2D,filter,gl.LINEAR);
 for(const wrap of [gl.TEXTURE_WRAP_S,gl.TEXTURE_WRAP_T])gl.texParameteri(gl.TEXTURE_2D,wrap,repeat?gl.REPEAT:gl.CLAMP_TO_EDGE);
 gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,w,h,0,gl.RGBA,gl.UNSIGNED_BYTE,image);
 return {tex,w,h};
 }
 const solid=(r,g,b)=>texture(1,1,new Uint8Array([r,g,b,255]));
 const white=solid(255,255,255),black=solid(0,0,0),neutral=solid(127,127,127);
 const noise=texture(256,256,Uint8Array.from({length:256*256*4},(_,i)=>i%4===3?255:Math.random()*256),true);
 // Some packages omit the engine's shared tileable noise and caustic maps.
 function field(name){
 const pixels=new Uint8Array(256*256*4);
 const hash=(x,y,k)=>{const v=Math.sin((x&15)*127.1+(y&15)*311.7+k*41.7)*43758.5453;return v-Math.floor(v);};
 for(let i=0;i<65536;i++){
 const x=(i%256)/16,y=(i>>8)/16,a=Math.floor(x),b=Math.floor(y);
 if(name.startsWith("pattern/")){
 let first=100,second=100;
 for(let u=a-1;u<=a+1;u++)for(let v=b-1;v<=b+1;v++){
 const r=(x-u-hash(u,v,0))**2+(y-v-hash(u,v,1))**2;
 if(r<first){second=first;first=r;}else second=Math.min(second,r);
 }
 const edge=Math.sqrt(second)-Math.sqrt(first);
 pixels.fill(136*Math.exp(-edge*(name.endsWith("_local")?24:12)),4*i,4*i+3);
 }else{
 const smooth=t=>t*t*(3-2*t),s=smooth(x-a),t=smooth(y-b);
 for(let k=0;k<3;k++){
 const row=j=>(1-s)*hash(a,j,k)+s*hash(a+1,j,k);
 pixels[i*4+k]=255*((1-t)*row(b)+t*row(b+1));
 }
 }
 pixels[i*4+3]=255;
 }
 return texture(256,256,pixels,true);
 }
 async function load(name){
 if(!name||name==="util/black")return black;
 if(name==="util/noflow")return neutral;
 if(name==="util/noise")return noise;
 if(textures.has(name))return textures.get(name);
 const entry=files["materials/"+name+".tex"];
 if(!entry&&["pattern/voronoi_local","pattern/voronoi","util/perlin_256","util/uniform_256","util/clouds_256"].includes(name)){
 const tex=field(name);textures.set(name,tex);return tex;
 }
 if(!entry)return white;
 const bitmap=await createImageBitmap(await (await fetch(entry.url)).blob(),{premultiplyAlpha:"none",colorSpaceConversion:"none"});
 const tex=texture(bitmap.width,bitmap.height,bitmap,/noise|phase|normal/i.test(name));bitmap.close();textures.set(name,tex);return tex;
 }
 function target(key,w,h){
 key+="/"+w+"x"+h;
 if(pool.has(key))return pool.get(key);
 const t=texture(w,h,null);t.fbo=gl.createFramebuffer();gl.bindFramebuffer(gl.FRAMEBUFFER,t.fbo);
 gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.COLOR_ATTACHMENT0,gl.TEXTURE_2D,t.tex,0);
 gl.clearColor(0,0,0,0);gl.clear(gl.COLOR_BUFFER_BIT);
 pool.set(key,t);return t;
 }
 const buffer=gl.createBuffer(),indices=gl.createBuffer();
 const quad=new Float32Array([-1,-1,0,0,1,-1,1,0,-1,1,0,1,1,1,1,1]);
 function draw(shader,inputs,dest,values,points=quad,triangles=null){
 gl.bindFramebuffer(gl.FRAMEBUFFER,dest?.fbo||null);
 gl.viewport(0,0,dest?.w||gl.canvas.width,dest?.h||gl.canvas.height);
 if(dest){gl.disable(gl.BLEND);gl.clearColor(0,0,0,0);gl.clear(gl.COLOR_BUFFER_BIT);}
 if(!dest||triangles){gl.enable(gl.BLEND);gl.blendFuncSeparate(gl.SRC_ALPHA,values.additive?gl.ONE:gl.ONE_MINUS_SRC_ALPHA,gl.ONE,gl.ONE_MINUS_SRC_ALPHA);}
 gl.useProgram(shader.p);
 for(const [key,type,loc,size] of shader.uniforms){
 let x=values[key];
 if(type===C.SAMPLER_2D){
 const j=Number(key.match(/\d+/)?.[0]||0);
 const t=inputs[j]||black;
 gl.activeTexture(gl.TEXTURE0+j);gl.bindTexture(gl.TEXTURE_2D,t.tex);gl.uniform1i(loc,j);continue;
 }
 if(type===C.FLOAT_MAT4){gl.uniformMatrix4fv(loc,false,ident);continue;}
 if(key.match(/^g_Texture\d+Resolution/)){const t=inputs[Number(key.match(/\d+/)[0])]||inputs[0];x=[t.w,t.h,t.w,t.h];}
 if(/^[gu]_AudioSpectrum/.test(key)){gl.uniform1fv(loc,values.audio.slice(0,size));continue;}
 if(x===undefined)continue;
 if(type===C.FLOAT)gl.uniform1f(loc,Number(x));else if(type===C.INT||type===C.BOOL)gl.uniform1i(loc,Number(x));
 else if(type===C.FLOAT_VEC2)gl.uniform2fv(loc,x.slice(0,2));else if(type===C.FLOAT_VEC3)gl.uniform3fv(loc,x.slice(0,3));else if(type===C.FLOAT_VEC4)gl.uniform4fv(loc,x.slice(0,4));
 }
 gl.bindBuffer(gl.ARRAY_BUFFER,buffer);gl.bufferData(gl.ARRAY_BUFFER,points,gl.STREAM_DRAW);
 for(let j=0;j<2;j++){gl.enableVertexAttribArray(j);gl.vertexAttribPointer(j,2,gl.FLOAT,false,16,j*8);}
 if(triangles){gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER,indices);gl.bufferData(gl.ELEMENT_ARRAY_BUFFER,triangles,gl.STREAM_DRAW);gl.drawElements(gl.TRIANGLES,triangles.length,gl.UNSIGNED_SHORT,0);}
 else gl.drawArrays(gl.TRIANGLE_STRIP,0,4);
 }
 const blit=program("attribute vec2 a_Position;attribute vec2 a_TexCoord;varying vec2 uv;void main(){gl_Position=vec4(a_Position,0.,1.);uv=a_TexCoord;}","uniform sampler2D g_Texture0;uniform vec4 tint;varying vec2 uv;void main(){gl_FragColor=texture(g_Texture0,uv)*tint;}");
 async function passes(layer){
 const passes=[];
 for(const e of layer.effects||[]){
 if(val(e.visible)===false)continue;
 const def=files[e.file];
 if(!def?.passes){report.skipped++;continue;}
 let n=0;
 for(const pass of def.passes){
 const material=files[pass.material]?.passes?.[0];if(!material)continue;
 const props=e.passes?.[n++]||{},name=material.shader;
 const vs=files["shaders/"+name+".vert"],fs=files["shaders/"+name+".frag"];
 if(!vs||!fs){report.skipped++;continue;}
 const flags={},params={},samplers=[],defaults=[],bindings=pass.bind||[];
 for(const line of (vs+"\n"+fs).split("\n")){
 const meta=line.slice(line.indexOf("{"));if(!meta.startsWith('{"'))continue;
 let m;try{m=JSON.parse(meta)}catch{continue;}
 if(line.includes("[COMBO]")){flags[m.combo]=m.default??0;continue;}
 const uniform=line.match(/uniform\s+\w+\s+(\w+)/)?.[1];if(!uniform)continue;
 if(line.includes("sampler2D")){
 const j=Number(uniform.match(/\d+/)?.[0]||0);
 const path=props.textures?.[j]??material.textures?.[j];
 if(m.combo)flags[m.combo]=path?1:0;
 defaults[j]=path||m.default;
 }else if(m.material){
 const v=props.constantshadervalues?.[m.material]??material.constantshadervalues?.[m.material]??m.default;
 if(v!=null)params[uniform]=numbers(v);
 }
 }
 Object.assign(flags,material.combos,props.combos);
 let shader;
 try{shader=program(vs,fs,flags);}catch(err){report.skipped++;console.error(name,err.message);continue;}
 for(let j=1;j<Math.max(defaults.length,props.textures?.length||0,material.textures?.length||0);j++)samplers[j]=await load(defaults[j]||props.textures?.[j]||material.textures?.[j]);
 for(const [key,type] of shader.uniforms){
 if(type===gl.SAMPLER_2D){
 const index=Number(key.match(/\d+/)?.[0]||0);
 if(index>0&&!samplers[index]&&!bindings.some(b=>b.index===index))console.warn("Missing sampler",name,key);
 }}
 passes.push({shader,bindings,samplers,params,target:pass.target});report.compiled++;
 }
 }
 return passes;
 }
 function apply(layer,inputs,values){
 let src=inputs;
 const factor=layer.full?1:Math.min(1,gl.canvas.width/3840,2200/Math.max(src.w,src.h));
 const w=Math.max(2,Math.round(src.w*factor)),h=Math.max(2,Math.round(src.h*factor));
 let idx=0;
 const named=key=>{const scale=/Eight/.test(key)?8:/Half/.test(key)?2:1;return target(layer.id+key,Math.max(1,w/scale|0),Math.max(1,h/scale|0));};
 for(const pass of layer.passes){
 const dst=pass.target?named(pass.target):target("scratch"+(idx++%2),w,h);
 const textures=pass.samplers.slice();textures[0]=src;
 for(const bind of pass.bindings)textures[bind.index]=bind.name==="previous"?src:named(bind.name);
 draw(pass.shader,textures,dst,{...pass.params,...values});
 if(!pass.target)src=dst;
 }
 return src;
 }
 function capture(){
 const t=target("snapshot",gl.canvas.width,gl.canvas.height);
 gl.bindFramebuffer(gl.FRAMEBUFFER,null);
 gl.bindTexture(gl.TEXTURE_2D,t.tex);
 gl.copyTexSubImage2D(gl.TEXTURE_2D,0,0,0,0,0,t.w,t.h);
 return t;
 }
 return {passes,apply,load,report,draw,blit,capture,target};
};
