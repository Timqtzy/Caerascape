'use strict';
class Vec3 {
    constructor(x=0,y=x,z=x){ this.x=x;this.y=y;this.z=z }
    copy(){return new Vec3(this.x,this.y,this.z)}
}
class Vec2 extends Vec3 {}
const input={cursorWorldPosition:null};
const __audio={average:Array(32).fill(0),left:Array(32).fill(0),right:Array(32).fill(0)};
const engine={runtime:0,frametime:0,AUDIO_RESOLUTION_32:32,
    registerAsset(){},registerAudioBuffers(){return __audio}};
const __layers=[];
let __sound=null;
const thisScene={
    getLayer(k){return __layers.find(l=>l.name===k||l.id===k)||null},
    getLayerIndex(k){return __layers.indexOf(this.getLayer(k))},
    createLayer(o){
        const layer={origin:new Vec3(),scale:new Vec3(1),angles:new Vec3(),visible:false,alpha:1,
            frame:0,play(){
                if(this.sound?.[0] && this.name!=='Music') __sound=[this.sound[0],this.volume??1];
            },pause(){},stop(){},isPlaying(){return false},
            getEffect(){return null},getTextureAnimation(){return {pause(){},play(){},setFrame(n){layer.frame=n}}},...o};
        __layers.push(layer);
        return layer;
    },
    destroyLayer(l){const i=__layers.indexOf(l);if(i>=0)__layers.splice(i,1)}
};
function __tick(raw){
    const [time,dt,x,y,tap,left,right]=JSON.parse(raw);
    engine.runtime=time;engine.frametime=dt;
    input.cursorWorldPosition=new Vec3(x,y,0);
    for(let i=0;i<32;i++){
        __audio.left[i]=left[i];__audio.right[i]=right[i];
        __audio.average[i]=(left[i]+right[i])/2;
    }
    __sound=null;
    if(tap)cursorClick();
    update(new Vec3());
    const item=cache.find(c=>c.layer.visible);
    if(!item)return 'null';
    const l=item.layer;
    const overlays=__layers.filter(a=>a.visible && [161,162,164,165].includes(a.id))
        .map(a=>[a.id,a.frame,a.origin.x,a.origin.y]);
    const alpha=[145,146,147,166,167,168,160].map(id=>{
        const a=thisScene.getLayer(id);
        return a?.visible?a.alpha:0;
    });
    return JSON.stringify({body:[item.id,l.frame,l.origin.x,l.origin.y,l.scale.x<0],
        overlays,alpha,front:item.front===true,sound:__sound});
}
