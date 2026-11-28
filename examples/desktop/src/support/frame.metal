#include <metal_stdlib>
using namespace metal;

struct FrameVertex {
    float4 position;
    float4 color;
    float2 uv;
    float2 padding;
    float4 uv_plane;
    float4 uv_gradient;
};

struct RasterVertex {
    float4 position [[position]];
    float4 color;
    float2 uv;
    float4 uv_plane [[flat]];
    float4 uv_gradient [[flat]];
};

vertex RasterVertex frame_vertex(const device FrameVertex* vertices [[buffer(0)]],
                                uint index [[vertex_id]]) {
    FrameVertex input = vertices[index];
    return {input.position, input.color, input.uv, input.uv_plane, input.uv_gradient};
}

fragment float4 frame_fragment(RasterVertex input [[stage_in]],
                               texture2d<float> image [[texture(0)]],
                               sampler sampling [[sampler(0)]],
                               constant float2 &logical_per_pixel [[buffer(0)]]) {
    float2 uv = input.uv;
    if (input.uv_plane.z != 0.0) {
        float2 point = input.position.xy * logical_per_pixel - 0.5;
        uv = input.uv_plane.xy + input.uv_gradient.xy * point.x
            + input.uv_gradient.zw * point.y;
    }
    float4 color = image.sample(sampling, uv) * input.color;
    if (color.a <= 0.0) {
        discard_fragment();
    }
    return color;
}

struct PresentVertex {
    float4 position [[position]];
    float2 uv;
};

vertex PresentVertex present_vertex(uint index [[vertex_id]]) {
    float2 uv = float2(float((index << 1) & 2), float(index & 2));
    return {float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0), uv};
}

fragment float4 present_antialias(PresentVertex input [[stage_in]],
                                  texture2d<float> scene [[texture(0)]]) {
    constexpr sampler linear_filter(coord::normalized, address::clamp_to_edge, filter::linear);
    float2 texel = 1.0 / float2(float(scene.get_width()), float(scene.get_height()));
    const float4 luma = float4(0.299, 0.587, 0.114, 0.25);
    float4 center = scene.sample(linear_filter, input.uv);
    float2 dx = float2(texel.x, 0.0);
    float2 dy = float2(0.0, texel.y);
    float2 gradient = float2(
        dot(scene.sample(linear_filter, input.uv + dx) - scene.sample(linear_filter, input.uv - dx), luma),
        dot(scene.sample(linear_filter, input.uv + dy) - scene.sample(linear_filter, input.uv - dy), luma));
    float major = max(abs(gradient.x), abs(gradient.y));
    float minor = min(abs(gradient.x), abs(gradient.y));
    if (major < 0.08 || minor < major * 0.2) {
        return center;
    }
    float2 offset = gradient * texel * (0.5 / major);
    float4 sides = scene.sample(linear_filter, input.uv + offset, level(0.0))
                 + scene.sample(linear_filter, input.uv - offset, level(0.0));
    return center * 0.5 + sides * 0.25;
}
