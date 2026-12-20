// Caerascape's local browser helper. No HTTP server or debugging port.
const fs=require("node:fs"),path=require("node:path"),readline=require("node:readline");
const {chromium}=require("playwright-core");
const root=fs.realpathSync(process.argv[2]), speed=Number(process.argv[3])||1;
const test=process.argv.includes("--check");
const project=JSON.parse(fs.readFileSync(path.join(root,"project.json"),"utf8").replace(/^\uFEFF/,""));
const kind=project.type.toLowerCase(), web=kind==="web", scene=kind==="scene";
const origin="https://caerascape.invalid";
const out=process.stdout;
const log=(...args)=>process.stderr.write(args.join(" ")+"\n");
const linux=process.platform==="linux";
const bin=linux?["/usr/bin/chromium","/usr/bin/chromium-browser","/usr/bin/google-chrome","/usr/bin/microsoft-edge"].find(fs.existsSync):undefined;
let browser;
async function open(){
 const mute=test||process.argv.includes("--mute");
 browser=await chromium.launch({headless:true,chromiumSandbox:true,...(linux?{executablePath:bin}:{channel:"msedge"}),
 ignoreDefaultArgs:mute?[]:["--mute-audio"],args:["--autoplay-policy=no-user-gesture-required","--enable-webgl","--disable-background-timer-throttling"]});
 const page=await browser.newPage({viewport:{width:1600,height:900},serviceWorkers:"block",acceptDownloads:false});
 page.on("pageerror",e=>log("page:",e.message.slice(0,450)));
 page.on("console",m=>{if(m.type()==="error"||test)log(m.text().slice(0,700))});
 page.on("popup",p=>p.close());
 await page.routeWebSocket("**/*",ws=>ws.close());
 await page.route("**/*",async route=>{
 try{
 const u=new URL(route.request().url());
 if(u.origin!==origin||route.request().method()!=="GET")return route.abort();
 const rel=decodeURIComponent(u.pathname.slice(1)),p=path.resolve(root,rel);
 const headers={"Content-Security-Policy":"default-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; connect-src 'self'; object-src 'none'; frame-src 'none'; form-action 'none'; base-uri 'none'; worker-src 'none'"};
 if(!web&&rel==="index.html")return route.fulfill({contentType:"text/html",headers,body:'<!doctype html><style>*{margin:0}body{overflow:hidden;background:black}canvas,video{position:absolute;width:100%;height:100%}</style><canvas id="stage" width="1600" height="900"></canvas><canvas id="hud" width="1600" height="900"></canvas>'});
 if(!fs.existsSync(p)||!fs.realpathSync(p).startsWith(root+path.sep)||!fs.statSync(p).isFile()){
 if(test)log("Unavailable project resource",rel);
 return route.abort();
 }
 if(/\.(mp3|mp4|ogg)$/i.test(rel)){
 const data=fs.readFileSync(p),range=route.request().headers().range?.match(/^bytes=(\d+)-(\d*)/);
 const start=Number(range?.[1]||0),end=Number(range?.[2]||data.length-1);
 headers["Accept-Ranges"]="bytes";
 if(range)headers["Content-Range"]="bytes "+start+"-"+end+"/"+data.length;
 return route.fulfill({headers,status:range?206:200,body:data.subarray(start,end+1),contentType:rel.endsWith(".mp4")?"video/mp4":rel.endsWith(".ogg")?"audio/ogg":"audio/mpeg"});
 }
 await route.fulfill({path:p,headers});
 }catch{await route.abort().catch(()=>{});}
 });
 await page.goto(origin+"/index.html",{waitUntil:"domcontentloaded"});
 if(scene){
 for(const file of ["rig.js","fx.js","scenes.js"])await page.evaluate(fs.readFileSync(path.join(__dirname,file),"utf8"));
 await page.evaluate(async s=>{await window.startScene(s)},speed);
 }else if(web){
 await page.waitForFunction(()=>window.wallpaperPropertyListener!=null);
 await page.evaluate(props=>{window.wallpaperPropertyListener.applyUserProperties(props)},project.general.properties);
 await page.waitForFunction(()=>typeof spineData!=="undefined"&&spineData?.state);
 }else{
 await page.evaluate(async ([file,s])=>{
 const v=document.createElement("video");v.autoplay=true;v.loop=true;v.playsInline=true;v.playbackRate=s;v.src=encodeURIComponent(file);document.body.append(v);await v.play();
 },[project.file,speed]);
 }
 return page;
}
async function main(){
 const page=await open();
 let pressed=false;
 async function move([x,y,down]){
 await page.mouse.move(x,y);
 if(down!==pressed){if(down)await page.mouse.down();else await page.mouse.up();pressed=down;}
 }
 if(test){
 const dir=path.resolve(process.cwd(),"target","verify-"+path.basename(root));
 if(web){
 await page.waitForFunction(()=>acceptingClick && spineData.state.getCurrent(0)?.animation.name==="Idle_01",null,{timeout:60000});
 await page.mouse.click(940,710,{delay:120});
 await page.waitForTimeout(350);
 log("After click",await page.evaluate(()=>spineData.state.tracks.map(t=>t?.animation.name).join(" ")));
 }
 await page.waitForTimeout(500);
 for(let i=0;i<5;i++){
 const scale=i===0?1:512/1600;
 const [x,y,pressed]=[[750,360,false],[900,485,true],[990,330,false]][i%3];
 await move([x*scale,y*scale,pressed]);
 await page.waitForTimeout(440);
 if(i===0)await page.setViewportSize({width:512,height:288});
 await page.screenshot({path:dir+"-"+i+".jpg",type:"jpeg",quality:86});
 }
 log("ready",path.basename(root),await page.evaluate(()=>window.statusReport?.()||document.querySelector("video")?.currentTime||spineData.state.getCurrent(0)?.animation?.name));
 }else{
 const commands=readline.createInterface({input:process.stdin});
 let mouse=null;
 commands.on("line",line=>{try{mouse=JSON.parse(line)}catch{}});
 commands.on("close",()=>browser.close().finally(()=>process.exit(0)));
 while(browser.isConnected()){
 const t=Date.now();
 if(mouse){const next=mouse;mouse=null;await move(next);}
 const jpg=await page.screenshot({type:"jpeg",quality:88,timeout:12000});
 const head=Buffer.alloc(4);head.writeUInt32LE(jpg.length);
 if(!out.write(Buffer.concat([head,jpg])))await new Promise(r=>out.once("drain",r));
 const rest=33-(Date.now()-t);if(rest>0)await page.waitForTimeout(rest);
 }
 }
}
main().catch(e=>{log(e.stack);process.exitCode=1}).finally(()=>browser?.close());
