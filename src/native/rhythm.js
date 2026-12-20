'use strict';
const clamp=(x,a=0,b=1)=>Math.max(a,Math.min(b,x));
const mix=(x,y,t)=>x+(y-x)*t;
const LocalAnimation={
 limits:[.65,1.55],
 score(id,span,period){
    const n=Math.round(span/(4*period))*4, lengths=[.03125,.0625,.125,.25,.5,1,2,4,8];
    return [n<8?lengths:lengths.concat(n-4,n,n+4),this.limits,[0,0]];
 }
};
const tracks=[];
function __tick(raw){
 const [now,dt,bins,indices]=JSON.parse(raw);
 Tempo.feed(bins,now);
 const beat=Tempo.read(now);
 const times=indices.map((index,i)=>{
    const [id,span]=timing[index];
    if(tracks[i]?.id!==id){
        tracks[i]=Score.create(id,span);
        Score.pickup(tracks[i],beat,0);
    }
    const track=tracks[i];
    return Score.advance(track,Score.elapsed(track,dt,beat),beat)/1000;
 });
 return JSON.stringify(times);
}
