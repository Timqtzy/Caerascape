#version 330 core
// R stores surface height. G stores caster height. Both follow the animated mesh.
uniform sampler2D g_Texture0, g_Texture1;
uniform vec4 tint; // shadow steps, AO steps, volume steps, soft filter
uniform vec2 light;
uniform float relief;
in vec2 uv;
out vec4 pixel;
#define px (1.0/vec2(textureSize(g_Texture0,0)))
vec2 heightAt(vec2 p){
    if(any(lessThan(p,vec2(0)))||any(greaterThan(p,vec2(1))))return vec2(0);
    vec2 h=texture(g_Texture1,p).rg;
    if(relief>0.){
        float l=dot(texture(g_Texture0,p).rgb,vec3(.2126,.7152,.0722));
        h+=relief*l;
    }
    return h;
}
vec2 disk(float i,float n){
    float a=i*2.399963;
    return vec2(cos(a),sin(a))*sqrt((i+.5)/n);
}
void main(){
    vec2 delta=(light-uv)/px;
    vec2 ray=delta/max(260.,length(delta));
    float h=heightAt(uv).r;
    float shadow=0.,ao=0.;
    if(tint.x>0.){
        // Search along the light ray, then filter depth comparisons with
        // a penumbra that grows with blocker-to-receiver separation.
        float blockers=0.,gap=0.,peak=0.,where=0.;
        for(int i=0;i<int(tint.x);++i){
            float t=(float(i)+.5)/tint.x;
            float d=heightAt(uv+ray*px*(t*62.)).g-h-t*.75-.009;
            if(d>0.){gap+=d;blockers+=1.;}
            if(d>peak){peak=d;where=t;}
        }
        if(blockers>0.){
            shadow=smoothstep(0.,.075,peak);
            if(tint.w>0.){
                float penumbra=1.+18.*gap/blockers;
                float cover=0.;
                for(int i=0;i<int(tint.x);++i){
                    vec2 offset=ray*(where*62.)+disk(float(i),tint.x)*penumbra;
                    cover+=smoothstep(.009,.055,heightAt(uv+px*offset).g-h-where*.75);
                }
                shadow=cover/tint.x;
            }
        }
    }
    if(tint.y>0.){
        // Orthographic screen-space hemisphere with a short range falloff.
        for(int i=0;i<int(tint.y);++i){
            vec2 offset=disk(float(i),tint.y)*26.;
            float dz=(heightAt(uv+px*offset).r-h-.008)*90.;
            float distanceToSample=length(vec3(offset,dz));
            ao+=max(dz,0.)/max(distanceToSample,1.)*(1.-smoothstep(18.,85.,distanceToSample));
        }
        ao=clamp(ao*2.8/tint.y,0.,1.);
    }
    vec3 scatter=vec3(0.);
    if(tint.z>0.){
        // Integrate scattered radiance along the projected light shaft.
        float transmission=1.;
        for(int i=0;i<int(tint.z);++i){
            float t=(float(i)+.5)/tint.z;
            vec2 p=mix(uv,light,t);
            float density=heightAt(p).r;
            transmission*=exp(-(1.2+4.*density)/tint.z);
            vec3 emission=texture(g_Texture0,p).rgb;
            scatter+=transmission*max(emission-.35,vec3(0.))/tint.z;
        }
        scatter+=vec3(1.,.88,.72)*transmission*.22*exp(-length(delta)*.0025);
    }
    pixel=vec4(scatter,shadow*.48+ao*.52);
}