#define mul(v,m) ((m)*(v))
#define M_PI 3.14159265
#define M_PI_2 6.28318531
#define CAST2 vec2
#define CAST3 vec3
#define CAST4 vec4
#define frac fract
#define lerp mix
#define texSample2D texture
#define texSample2DLod textureLod
#define atan2 atan
#define saturate(x) clamp(x,0.0,1.0)
vec2 rotateVec2(vec2 v,float a){float c=cos(a),s=sin(a);return mat2(c,s,-s,c)*v;}
float luma(vec3 c){return dot(c,vec3(.299,.587,.114));}
vec3 burn(vec3 a,vec3 b){return max(vec3(0.),1.-(1.-a)/max(b,vec3(0.00001)));}
vec3 dodge(vec3 a,vec3 b){return min(vec3(1.),a/max(1.-b,vec3(0.00001)));}
vec3 overlay(vec3 a,vec3 b){return mix(2.*a*b,1.-2.*(1.-a)*(1.-b),step(vec3(.5),a));}
vec3 ApplyBlending(int mode,vec3 a,vec3 b,float k){
 vec3 c=b;
 if(mode==1||mode==5)c=min(a,b);
 if(mode==2)c=a*b;
 if(mode==3)c=burn(a,b);
 if(mode==4||mode==20)c=max(vec3(0.),a+b-1.);
 if(mode==6||mode==10)c=max(a,b);
 if(mode==7)c=a+b-a*b;
 if(mode==8)c=dodge(a,b);
 if(mode==9)c=min(a+b,vec3(1.));
 if(mode==11)c=overlay(a,b);
 if(mode==12)c=a+(2.*b-1.)*mix(a-a*a,sqrt(max(a,vec3(0.)))-a,step(vec3(.5),b));
 if(mode==13)c=overlay(b,a);
 if(mode==14||mode==17){c=mix(burn(a,2.*b),dodge(a,2.*b-1.),step(vec3(.5),b));if(mode==17)c=step(vec3(.5),c);}
 if(mode==15)c=clamp(a+2.*b-1.,0.,1.);
 if(mode==16)c=min(max(a,2.*b-1.),2.*b);
 if(mode==18)c=abs(a-b);
 if(mode==19)c=a+b-2.*a*b;
 if(mode==21)c=dodge(a*a,b);
 if(mode==22)c=dodge(b*b,a);
 if(mode==23)c=1.-abs(a-b);
 if(mode==24)c=(a+b)*.5;
 if(mode==25)c=1.-abs(1.-a-b);
 if(mode==30)c=b*max(max(a.r,a.g),a.b);
 if(mode==31)c=a+b;
 if(mode==32)c=a+a*b;
 return mix(a,c,k);
}
#define blur3a(p,d) (texture(g_Texture0,p)*0.5+0.25*(texture(g_Texture0,(p)+(d))+texture(g_Texture0,(p)-(d))))
#define blur7a(p,d) (0.4*blur3a(p,d)+0.3*(blur3a((p)+1.7*(d),d)+blur3a((p)-1.7*(d),d)))
#define blur13a(p,d) (0.6*blur7a(p,d)+0.2*(blur7a((p)+3.2*(d),d)+blur7a((p)-3.2*(d),d)))
#define greyscale luma
vec3 hsv2rgb(vec3 c){vec3 p=abs(fract(c.xxx+vec3(0.,2./3.,1./3.))*6.-3.);return c.z*mix(vec3(1.),clamp(p-1.,0.,1.),c.y);}
