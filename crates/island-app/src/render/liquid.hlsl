// The liquid glass of the island. Black at the head, it clears all the way down to the
// foot. A wide edge bends what is behind it like a lens, stays clear as a shell round
// the ink, and gathers light from below.
//
// It builds on work under the MIT License. The projects and their licence texts are in
// THIRD_PARTY_NOTICES.md.
//
// Every length is in physical pixels, from the window's upper left corner.

cbuffer Glass : register(b0) {
    float4 gPill;        // centre, half size
    float4 gBubble;      // centre, half size (0 = none)
    float2 gSize;
    float gPillRadius;
    float gBubbleRadius;
    float gDip;          // pixels in a DIP
    float gMelt;         // how soft the bridge between pill and bubble is
    float gShoulder;     // size of a notch's curves, 0 as a floating island
    float gFrost;        // blur behind text, as a deviation
    float gLens;         // width of the edge that bends
    float gBend;         // pull at the very edge, as a share of that width
    float gSplit;        // how far the colours part along the pull
    float gSaturation;
    float gHead;         // ink at the top
    float gInk;          // ink behind the last lines, over a dark page
    float gFoot;         // ink at the clear foot
    float gShine;
    float4 gLight;       // centre, radius, how white
    float4 gArea;        // the part of the picture that is screen: left, top, right, bottom
    float gNeck;         // how soft the glass runs into the top edge of the screen
    float gShadow;
    float gFog;          // 1 while nothing is known of what lies behind: all ink
    float gCeiling;      // brightest the glass may get behind white text
    float4 gRim;         // color and strength of the pill's light
};

Texture2D gBack : register(t0);
Texture2D gBefore : register(t1);
SamplerState gLinear : register(s0);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
static const float3 INK = float3(9, 9, 12) / 255.0;
// The lens the light was drawn for, in DIPs. A small pill has a smaller one.
static const float LENS = 22;

float4 vs_main(uint id : SV_VertexID) : SV_Position {
    float2 p = float2((id << 1) & 2, id & 2);
    return float4(p * float2(2, -2) + float2(-1, 1), 0, 1);
}

float3 backdrop(float2 p, float lod) {
    // Past the edge of the screen there is nothing: the last row is seen again.
    float2 at = clamp(p, gArea.xy + 0.5, gArea.zw - 0.5);
    return gBack.SampleLevel(gLinear, at / gSize, lod).rgb;
}

// A gaussian blur gathered from a few taps on a golden-angle spiral, each of them
// already soft from the smaller pictures.
float3 frosted(float2 p, float sigma) {
    float lod = max(log2(sigma) - 0.2, 0);
    float3 sum = 0;
    float total = 0;
    [loop] for (int i = 0; i < 12; i++) {
        float f = i + 0.5;
        float r = sqrt(f / 12.0) * 2 * sigma;
        float a = f * 2.39996323;
        float w = exp(-0.5 * r * r / (sigma * sigma));
        sum += backdrop(p + r * float2(cos(a), sin(a)), lod) * w;
        total += w;
    }
    float3 soft = sum / total;
    return saturate(lerp(dot(soft, LUMA).xxx, soft, gSaturation));
}

// How soft the picture is where the lens pulls hardest, in steps of half the size.
static const float SOFT = 1.6;

float round_rect(float2 p, float2 half_size, float r) {
    float2 q = abs(p) - half_size + r;
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - r;
}

// A large box has corners that turn in more gradually than a circle.
// A pill, all corner, keeps its round ends.
float smooth_rect(float2 p, float2 half_size, float r) {
    float2 q = abs(p) - half_size + r;
    float2 c = max(q, 0);
    float boxy = saturate(1.6 - 1.6 * r / max(min(half_size.x, half_size.y), 1));
    float n = 2 + boxy;
    float corner = min(c.x, c.y) > 0 ? pow(pow(c.x, n) + pow(c.y, n), 1 / n) : max(c.x, c.y);
    return corner + min(max(q.x, q.y), 0) - r;
}

float melt(float a, float b, float k) {
    float h = saturate(0.5 + 0.5 * (a - b) / k);
    return lerp(a, b, h) - k * h * (1 - h);
}

// The curve on one side of a notch: a square, less a quarter circle.
float shoulder(float2 p, float edge, float side) {
    float s = gShoulder;
    // Mirrored so that the notch is always to the right of the curve.
    float2 q = float2((p.x - edge) * side, p.y);
    float box = max(max(-s - q.x, q.x - s), max(-s - q.y, q.y - s));
    return max(box, s - length(q - float2(-s, s)));
}

bool has_bubble() { return min(gBubble.z, gBubble.w) > 0.5; }

// As the bubble comes out of the pill the bridge grows with it.
float bridge() { return max(gMelt * saturate(min(gBubble.z, gBubble.w) / (12.0 * gDip)), 1e-3); }

float lens_of(float2 half_size) { return clamp(0.6 * min(half_size.x, half_size.y), 1, gLens); }

// The island alone, without what joins it to the edge of the screen.
float island(float2 p) {
    float d = smooth_rect(p - gPill.xy, gPill.zw, gPillRadius);
    if (gShoulder > 0) {
        d = min(d, shoulder(p, gPill.x - gPill.z, 1));
        d = min(d, shoulder(p, gPill.x + gPill.z, -1));
    }
    if (has_bubble())
        d = melt(round_rect(p - gBubble.xy, gBubble.zw, gBubbleRadius), d, bridge());
    return d;
}

// What lies above the screen is glass too. A drop on its way out of it, or back in,
// hangs on by a neck that thins as it moves off.
float shape(float2 p) {
    float d = island(p);
    return gNeck > 0.5 ? melt(d, p.y + 2, gNeck) : d;
}

// The same with corners at least as round as the lens is wide: the bend follows it,
// so that its direction turns smoothly round each corner.
float field(float2 p) {
    float r = max(gPillRadius, lens_of(gPill.zw));
    float d = round_rect(p - gPill.xy, gPill.zw, r);
    if (has_bubble())
        d = melt(round_rect(p - gBubble.xy, gBubble.zw, gBubbleRadius), d, bridge());
    return gNeck > 0.5 ? melt(d, p.y + 2, gNeck) : d;
}

float4 ps_main(float4 pos : SV_Position) : SV_Target {
    float2 p = pos.xy;
    float dist = shape(p);
    float mask = 1 - smoothstep(-0.7, 0.7, dist);
    float open = smoothstep(80, 140, 2 * gPill.w / gDip);

    // A soft shadow on the page, darker below. It ends before the window does, and the
    // curves of a notch cast none: it would show as a smudge beside them.
    float under = 0;
    if (gShadow > 0 && mask < 1) {
        float far = smooth_rect(p - gPill.xy, gPill.zw, gPillRadius);
        if (has_bubble()) far = min(far, round_rect(p - gBubble.xy, gBubble.zw, gBubbleRadius));
        float near = 1 - saturate(far / (lerp(16, 28, open) * gDip));
        float low = saturate((p.y - gPill.y + gPill.w) / (2 * gPill.w));
        float room = min(min(p.x, gSize.x - p.x), gSize.y - p.y);
        under = gShadow * near * near * near * (0.2 + 0.26 * low) * smoothstep(0, 10 * gDip, room);
        under *= smoothstep(0, 24 * gDip, gPill.y + gPill.w);
    }
    if (mask <= 0) return float4(0, 0, 0, under);

    // Which of the two this point belongs to.
    float4 body = gPill;
    float pill_share = 1;
    if (has_bubble()) {
        float near_pill = round_rect(p - gPill.xy, gPill.zw, gPillRadius);
        float near_bubble = round_rect(p - gBubble.xy, gBubble.zw, gBubbleRadius);
        pill_share = saturate(0.5 + (near_bubble - near_pill) / max(gMelt, 1.0));
        body = lerp(gBubble, gPill, pill_share);
    }
    float tall = smoothstep(80, 140, 2 * body.w / gDip);
    float lens = lens_of(body.zw);
    float depth = max(-dist, 0);
    float deep = saturate((p.y - body.y + body.w) / (2 * body.w));
    // What only swells out of the edge is still all of it black.
    float grown = gNeck > 0.5 ? smoothstep(10 * gDip, 52 * gDip, gPill.y + gPill.w) : 1;
    deep *= grown;
    float solid = (1 - gFog) * grown;

    // Ink: black at the head, thinning all the way down, nearly gone at the foot, which
    // starts below the last line of text. The frost thins with it.
    float bright = dot(backdrop(p, 5), LUMA);
    float clear = smoothstep(0.08, 0.85, deep);
    float reach = lerp(6, 28, tall) * gDip;
    float foot = smoothstep(-reach, -0.25 * reach, p.y - body.y - body.w) * solid;
    // A small pill has no room to clear on its way down, so it is glass from the top.
    float head = lerp(1, gHead * lerp(0.5, 1, tall), grown);
    float ink = lerp(head, gInk * lerp(0.5, 1, tall), clear);
    // Over a bright page there is as much as white text needs, and more higher up, so
    // that it clears downwards there too. A small pill has light close to its text.
    float ceiling = gCeiling
        * lerp(lerp(0.86, 0.6, deep), lerp(0.35, 1, smoothstep(0.25, 0.95, deep)), tall);
    float shown = max(bright, dot(backdrop(p, 3), LUMA)) * 0.96;
    ink = max(ink, saturate((shown - ceiling) / max(shown - 0.037, 1e-3)));
    ink = lerp(ink, gFoot + 0.1 * bright, foot);
    // The very edge stays clear, so the glass reads as a shell round the ink.
    float rise = smoothstep(0.25, 0.9, deep);
    float rim = lerp(3, 17, rise * rise) * gDip * lens / max(gLens, 1);
    ink *= lerp(lerp(1, 0.3, solid), 1, smoothstep(0, rim, depth));
    ink = lerp(ink, 1, gFog);

    float e = max(gDip, 0.75);
    float fd = field(p);
    float2 way = normalize(float2(field(p + float2(e, 0)) - fd, field(p + float2(0, e)) - fd) + 1e-6);
    float close = 1 - saturate(depth / lens);

    float3 glass = 0;
    [branch] if (ink < 0.985) {
        // Red bends a little more than blue, which gives the faint rainbow of thick glass.
        float2 pull = way * lens * gBend * close * close * solid;
        float frost = max(1 - 0.9 * foot, 0.27);
        // At the edge the lens stretches a thin stroke of text until its colours part
        // into a rainbow. The more it pulls, the softer the picture it pulls at.
        float soft = SOFT * close;
        float3 sharp = backdrop(p - pull, soft);
        [branch] if (dot(pull, pull) * gSplit * gSplit > 0.02) {
            sharp.r = backdrop(p - pull * (1 + gSplit), soft).r;
            sharp.b = backdrop(p - pull * (1 - gSplit), soft).b;
        }
        // Frost only where there is ink: the shell shows the page as it is.
        frost = lerp(0.27, frost, smoothstep(0, rim, depth));
        glass = gFrost > 0.3 ? lerp(sharp, frosted(p - pull, gFrost * lerp(0.6, 1, tall) * lerp(1, 0.4, clear)), frost) : sharp;
    }
    glass = glass * (1 - ink) * 0.96 + INK * ink;
    // Over a dark page clear glass would pass for black: it holds a little light itself.
    glass += 0.13 * (1 - bright) * (1 - bright) * lerp(lerp(0.7, 0, tall), 1, clear) * solid;

    // Light by depth under the surface. It comes from the upper left and gathers below.
    float2 dir = way;
    if (gShoulder > 0)
        dir = normalize(float2(shape(p + float2(e, 0)), shape(p + float2(0, e))) - dist + 1e-6);
    float at = depth / gDip;
    float below = smoothstep(-0.15, 0.85, dir.y) * solid;
    float facing = max(0, -dir.x * 0.5 - dir.y * 0.86);
    float away = max(0, dir.x * 0.5 + dir.y * 0.86);
    float white = exp(-at / (3.2 * lens / (LENS * gDip))) * 0.5 * below
        + exp(-at * at / 0.5) * (0.16 + 0.42 * below)
        + exp(-at * at / 1.7) * 0.55 * (facing * facing + 0.5 * away * away * away) * solid
        + exp(-at / 7) * 0.05 * close
        + 0.05 * smoothstep(0.6, 1, deep) * solid;
    glass += white * gShine;
    [branch] if (gRim.w > 0 && at < 10 && pill_share > 0) {
        // Leave the foot open to the page and white light under the color.
        float edge = saturate(1 - at / 10);
        float tint = gRim.w * edge * edge * pill_share * (1 - foot * tall) * solid;
        float light = white * gShine;
        float3 colored = saturate(glass + tint * (gRim.rgb * max(light, 1.1 * gShine) - light));
        // The color must never lift the glass past the room left for text. No text
        // comes near the very edge, where it may glow.
        float limit = lerp(max(ceiling, dot(saturate(glass), LUMA)), 1, saturate(1 - at / 5));
        glass = colored * min(1, limit / max(dot(colored, LUMA), 1e-3));
    }

    // Light let in where the pointer pressed.
    glass = lerp(glass, 1, saturate(gLight.w * max(1 - length(p - gLight.xy) / max(gLight.z, 1e-3), 0)));

    return float4(saturate(glass) * mask, mask + under * (1 - mask));
}

// Lets a pixel through only where the picture differs from the one before, so an
// occlusion query can tell whether anything behind the glass really changed.
void ps_changed(float4 pos : SV_Position) {
    int3 at = int3(pos.xy, 0);
    float3 off = abs(gBack.Load(at).rgb - gBefore.Load(at).rgb);
    if (max(max(off.r, off.g), off.b) < 1.5 / 255.0) discard;
}
