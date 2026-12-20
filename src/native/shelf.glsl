#version 330 core
in vec2 uv;
out vec4 pixel;
uniform float g_Time;
uniform vec3 base;
uniform float index;
uniform vec4 tap;
uniform float g_AudioSpectrum64Left[64],g_AudioSpectrum64Right[64];
void main(){
 vec2 p=(uv-vec2(.5,.43))*vec2(1.55,1.);
 float angle=atan(p.y,p.x)+g_Time*.025;
 float r=length(p);
 vec3 col=mix(base,vec3(.093,.039,.09),smoothstep(.1,1.04,r));
 col+=step(.5,fract(angle*3.81972))*.055*(1.-smoothstep(.25,1.,r));
 float x=uv.x*120.;
 int i=int(clamp(abs(x-60.),0.,63.));
 float a=.5*(g_AudioSpectrum64Left[i]+g_AudioSpectrum64Right[i]);
 col+=vec3(.65,.32,.27)*step(.25,fract(x))*step(abs(uv.y-.50),.004+.18*a);
 vec2 grid=uv*vec2(17.,9.);
 vec2 star=abs(fract(grid)-.5);
 float seed=fract(sin(dot(floor(grid),vec2(12.9898,78.233)))*3937.);
 float sparkle=smoothstep(.85,1.,seed)*(.65+.35*sin(g_Time*2.+40.*seed));
 col+=vec3(1.,.85,.61)*sparkle*(1.-smoothstep(.025,.21,star.x*2.+star.y+star.x*star.y*90.));
 float age=max(0.,g_Time-tap.z);
 float dist=length((uv-tap.xy)*vec2(1.778,1.));
 col+=vec3(1.,.65,.59)*tap.w*max(0.,1.-age*1.7)*(1.-smoothstep(0.,.008,abs(dist-age*.55)));
 col=mix(col,vec3(.095,.046,.087),1.-smoothstep(.14,.147,uv.y));
 vec2 b=(uv-vec2(.5,.071))*vec2(1.778,1.);
 float rim=length(vec2(max(abs(b.x)-.241,0.),b.y));
 col=mix(col,vec3(.99,.66,.69),1.-smoothstep(.002,.004,abs(rim-.048)));
 float dx=(b.x+.19)/.02;
 float spot=round(dx);
 if(spot>=0.&&spot<20.)col=mix(col,vec3(1.,.69,.64),1.-smoothstep(.003,.005,length(vec2((dx-spot)*.02,b.y))-(spot==index?.003:0.)));
 float arrow=abs(abs(b.x)-.256-abs(b.y)*.65);
 if(abs(b.y)<.019)col=mix(col,vec3(1.,.76,.66),1.-smoothstep(.002,.005,arrow));
 pixel=vec4(col,1.);
}
