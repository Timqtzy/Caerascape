cbuffer Params : register(b0) { float4 vertices[4]; float4 tint; };
struct Output { float4 position : SV_Position; float2 uv : TEXCOORD; };
Output vs(uint idx : SV_VertexID) {
    Output output;
    output.position = float4(vertices[idx].xy, 0, 1);
    output.uv = vertices[idx].zw;
    return output;
}
Texture2D source : register(t0);
SamplerState sampler0 : register(s0);
float4 ps(Output input) : SV_Target { return source.Sample(sampler0,input.uv) * tint; }
