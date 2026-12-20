window.startScene=async function(speed){
 const files=await (await fetch("resources.json")).json(),scene=files["scene.json"],settings=scene.general;
 const properties=(await (await fetch("project.json")).json()).general.properties||{};
 const canvas=document.querySelector("#stage"),gl=canvas.getContext("webgl2",{alpha:true,antialias:false,preserveDrawingBuffer:true});
 if(!gl)throw Error("WebGL2 unavailable");
 const fx=effects(gl,files), hud=document.querySelector("#hud").getContext("2d"),objects=scene.objects;
 const val=o=>o?.user&&properties[o.user]?properties[o.user].value:o?.value??o;
 const vec=(o,d="0 0 0")=>String(val(o)??d).trim().split(/\s+/).map(Number);
 const layers=[],emitters=[],texts=[],sounds=[];
 let down=0,pointer=[.5,.5],prev=pointer,pan=[0,0],cycles=0;
 addEventListener("mousemove",e=>pointer=[e.clientX/innerWidth,1-e.clientY/innerHeight]);
 addEventListener("mousedown",()=>down=1);addEventListener("mouseup",()=>down=0);
 const audio=new Float32Array(128),spectrum=new Uint8Array(128);
 let analyser;
 const clock=async o=>{
 const code=o.text.script;
 if(!code)return ()=>val(o.text);
 const fields=o.text.scriptproperties||{};
 let defaults={};
 const builder=new Proxy({}, {get:(_,name)=>name==="finish"?()=>defaults:spec=>{defaults[spec.name]=val(fields[spec.name])??spec.value;return builder;}});
 const uri=URL.createObjectURL(new Blob(["const createScriptProperties=()=>window.buildProps;\n",code],{type:"text/javascript"}));
 window.buildProps=builder;
 try{
 const mod=await import(uri);
 const get=()=>mod.update(val(o.text));
 get();return get;
 }catch(e){console.error("clock",e.message);return ()=>val(o.text);}
 finally{URL.revokeObjectURL(uri);}
 };
 for(const o of objects){
 if(val(o.visible)===false)continue;
 if(o.text){texts.push([o,await clock(o)]);continue;}
 if(o.sound?.length&&files[o.sound[0]]){
 const media=new Audio(files[o.sound[0]]);media.loop=o.playbackmode==="loop";media.volume=Math.max(0,Math.min(1,val(o.volume)??1));media.playbackRate=speed;
 const ctx=new AudioContext();analyser=ctx.createAnalyser();analyser.fftSize=256;ctx.createMediaElementSource(media).connect(analyser).connect(ctx.destination);
 sounds.push(media);if(!o.startsilent)media.play().catch(e=>console.error("audio",e.message));continue;
 }
 if(o.particle&&files[o.particle]){emitters.push([o,files[o.particle]]);continue;}
 if(!o.image)continue;
 if(o.image.endsWith("/composelayer.json")||o.image.endsWith("/fullscreenlayer.json")){
 const full=o.image.endsWith("/fullscreenlayer.json");
 const layer={id:o.id,obj:o,full,additive:!full,passes:await fx.passes(o)};
 if(!full)layer.source=fx.target("visualizer",960,960);
 if(layer.passes.length)layers.push(layer);
 continue;
 }
 const model=files[o.image],mat=files[model?.material]?.passes?.[0];
 const name=mat?.textures?.[0]||o.image.slice(7,-5);
 if(!files["materials/"+name+".tex"])continue;
 let rig;
 if(model?.puppet&&files[model.puppet])rig=await readRig(files[model.puppet],o.animationlayers||[]);
 const layer={id:o.id,obj:o,source:await fx.load(name),rig,passes:await fx.passes(o)};
 layers.push(layer);
 }
 function world(o){
 const [x,y]=vec(o.origin),[sx,sy]=vec(o.scale,"1 1 1"),rot=vec(o.angles)[2]||0;
 let p=objects.find(v=>v.id===o.parent);
 if(!p)return [x,y,sx,sy,rot];
 const [a,b,c,d,r]=world(p);
 return [a+x*c*Math.cos(r)-y*d*Math.sin(r),b+x*c*Math.sin(r)+y*d*Math.cos(r),sx*c,sy*d,rot+r];
 }
 function alpha(o,t){
 if(!o)return 1;
 if(val(o.visible)===false)return 0;
 const keys=o.alpha?.animation?.c0,opts=o.alpha?.animation?.options;
 let v=val(o.alpha)??1;
 if(keys?.length){
 const f=t*opts.fps,j=keys.findIndex(k=>k.frame>=f);
 if(j<0)v=keys.at(-1).value;else if(!j)v=keys[0].value;else{const a=keys[j-1],b=keys[j];v=a.value+(b.value-a.value)*(f-a.frame)/(b.frame-a.frame);}
 }
 return v*(o.parent?alpha(objects.find(p=>p.id===o.parent),t):1);
 }
 function geometry(layer){
 const o=layer.obj,[w,h]=vec(o.size),[x,y,sx,sy,r]=world(o);
 const src=layer.rig?layer.rig.pose(time):[-w/2,h/2,0,0,w/2,h/2,1,0,-w/2,-h/2,0,1,w/2,-h/2,1,1];
 const dest=layer.buffer??=new Float32Array(src.length),depth=vec(o.parallaxDepth,"1 1");
 const cos=Math.cos(r),sin=Math.sin(r);
 for(let i=0;i<src.length;i+=4){
 const ax=src[i]*sx,ay=src[i+1]*sy;
 dest[i]=(x+ax*cos-ay*sin)/1920-1+pan[0]*depth[0];
 dest[i+1]=(y+ay*cos+ax*sin)/1080-1+pan[1]*depth[1];
 dest[i+2]=src[i+2];dest[i+3]=src[i+3];
 }
 return dest;
 }
 function particles(o,p,t){
 const [ox,oy]=world(o),params=p.initializer||[];
 const random=n=>{const x=Math.sin(n*12.9898+o.id)*43758.5453;return x-Math.floor(x);};
 for(const em of p.emitter||[]){
 const [cx,cy]=vec(em.origin),[dx,dy]=vec(em.directions,"1 1 0");
 const limit=n=>params.find(q=>q.name===n+"random");
 const interp=(q,k,x,d)=>q?Number(vec(q.min)[k]||0)*(1-x)+Number(vec(q.max)[k]||0)*x:d;
 const life=Math.max(.1,interp(limit("lifetime"),0,.5,3));
 const n=Math.min(800,Math.ceil((em.rate||1)*life*(o.instanceoverride?.count??1)));
 const rain=/rain/i.test(o.particle),ember=/ember|torch/i.test(o.particle);
 for(let i=0;i<n;i++){
 let f=(t/life+random(i+10))%1,angle=random(i+31)*6.283,dist=random(i+12)*(em.distancemax||0);
 const vx=interp(limit("velocity"),0,random(i+9),0),vy=interp(limit("velocity"),1,random(i+3),0);
 const x=ox+cx+dx*dist*Math.cos(angle)+vx*life*f,y=oy+cy+dy*dist*Math.sin(angle)+vy*life*f;
 const size=Math.min(14,Math.max(.8,interp(limit("size"),0,random(i+8),3)*.32));
 hud.globalAlpha=Math.sin(f*Math.PI)*.57;
 hud.fillStyle=ember?"#ffa766":"#deecff";
 hud.fillRect(x,2160-y,rain?1:size,rain?size*8:size);
 }
 }
 hud.globalAlpha=1;
 }
 let time=0,last=performance.now();
 function update(){
 const now=performance.now(),dt=Math.min((now-last)/1000,.25)*speed;
 last=now;time+=dt;
 if(analyser){analyser.getByteFrequencyData(spectrum);for(let i=0;i<audio.length;i++)audio[i]=spectrum[i]/255;}
 const general={g_Time:time,g_Frametime:dt,g_PointerPosition:pointer,g_PointerPositionLast:prev,g_PointerState:[down,0,0,0],g_Screen:[1600,900,1/1600,1/900],audio};
 if(settings.cameraparallax)for(let i=0;i<2;i++){
 const shift=-(pointer[i]-.5)*settings.cameraparallaxamount*settings.cameraparallaxmouseinfluence;
 pan[i]+=(shift-pan[i])*Math.min(1,dt/Math.max(.02,settings.cameraparallaxdelay));
 }
 prev=pointer;
 gl.bindFramebuffer(gl.FRAMEBUFFER,null);gl.clearColor(...vec(settings.clearcolor),1);gl.clear(gl.COLOR_BUFFER_BIT);
 for(const layer of layers){
 const opacity=alpha(layer.obj,time);if(opacity<=0)continue;
 const src=layer.full?fx.capture():layer.source;
 const tex=fx.apply(layer,src,general);
 fx.draw(fx.blit,[tex],null,{additive:layer.additive,tint:[...vec(layer.obj.color,"1 1 1"),opacity]},layer.full?undefined:geometry(layer),layer.rig?.triangles);
 }
 hud.setTransform(1600/3840,0,0,900/2160,0,0);hud.clearRect(0,0,3840,2160);
 for(const [o,p] of emitters)particles(o,p,time);
 for(const [o,get] of texts){
 const [x,y,sx,sy]=world(o);hud.save();hud.translate(x,2160-y);hud.scale(sx,sy);
 hud.fillStyle="white";hud.globalAlpha=alpha(o,time);hud.textAlign="center";hud.font=(val(o.pointsize)||32)+"px sans-serif";hud.fillText(get(),0,0);hud.restore();
 }
 cycles++;setTimeout(()=>requestAnimationFrame(update),16);
 }
 window.statusReport=()=>JSON.stringify({...fx.report,layers:layers.length,rigs:layers.filter(l=>l.rig).length,tracks:layers.reduce((n,l)=>n+(l.rig?.tracks||0),0),cycles,glError:gl.getError(),audio:sounds.map(s=>s.currentTime)});
 update();
};
