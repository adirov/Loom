#import "CLoomMacDisplay.h"
#import "ScenePicture.h"
#import <AppKit/AppKit.h>
#import <CoreImage/CoreImage.h>

typedef struct { uint64_t id; size_t length; uint32_t state; uint32_t reason; } Answer;
typedef struct { uint32_t kind, flags; double frame[4], color[4], radii[4], args[6], shift[2], inner[2]; } LayerStyle;
typedef bool (*Sink)(uintptr_t,uint32_t,uint64_t,uint64_t,uint32_t,const LayerStyle *,const uint8_t *,size_t,const uint64_t *,size_t);
extern bool loom_ca_scene_asset(uint64_t,size_t,size_t,const uint8_t *,size_t) __attribute__((weak_import));
extern Answer loom_ca_open_direct(void) __attribute__((weak_import));

extern uint32_t loom_ca_present(uint64_t,uint64_t,double,uintptr_t,Sink) __attribute__((weak_import));
extern bool loom_ca_slide(uint64_t,uint64_t,uint32_t,double,double,uintptr_t,Sink) __attribute__((weak_import));
extern bool loom_ca_inside(uint64_t,uint64_t,uint32_t,uint32_t,uintptr_t,Sink) __attribute__((weak_import));
extern bool loom_ca_raise_in_scrolls(uint64_t,bool) __attribute__((weak_import));
extern bool loom_ca_route(uint64_t,uint64_t,uint32_t,uint32_t,uint32_t) __attribute__((weak_import));
extern uint64_t loom_ca_last(uint64_t,uint64_t,uint32_t) __attribute__((weak_import));
extern uint64_t loom_ca_hold(uint64_t,uint64_t,bool) __attribute__((weak_import));
extern uint64_t loom_ca_letters(uint64_t,uint64_t,uint32_t,uint32_t) __attribute__((weak_import));
extern bool loom_bridge_free(uint64_t) __attribute__((weak_import));

typedef struct { size_t count; double first[4]; } PatternFit;
extern PatternFit loom_ca_pattern_fit(double,double,size_t,size_t,uint32_t) __attribute__((weak_import));

typedef struct { double scale, x, y; } Placement;
extern Placement loom_ca_path_fit(double,double,double,double,double,double) __attribute__((weak_import));

typedef struct { size_t width, height; double center[4]; uint32_t sliced; } BitmapInfo;
extern BitmapInfo loom_ca_bitmap_info(uint64_t,uint64_t,uint32_t,size_t,size_t) __attribute__((weak_import));
extern bool loom_picture_read(uint64_t,uint8_t *,size_t) __attribute__((weak_import));

static CGColorSpaceRef srgbSpace(void) {
    static CGColorSpaceRef space;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB); });
    return space;
}

static CGColorSpaceRef deviceRgbSpace(void) {
    static CGColorSpaceRef space;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ space = CGColorSpaceCreateDeviceRGB(); });
    return space;
}

static inline uint64_t mixBytes(const void *ptr, size_t n) {
    const uint64_t *words = (const uint64_t *)ptr;
    size_t count = n / sizeof(uint64_t);
    uint64_t h = 0xcbf29ce484222325ULL;
    for (size_t i = 0; i < count; ++i) {
        h ^= words[i];
        h *= 0x100000001b3ULL;
    }
    return h ^ (h >> 33);
}

typedef struct { uint64_t bits[4]; CGColorRef color; BOOL valid; } SrgbCacheEntry;

static CGColorRef srgb(const double *v) {
    static SrgbCacheEntry cache[128];
    uint64_t bits[4];
    memcpy(bits, v, sizeof(bits));
    SrgbCacheEntry *e = &cache[mixBytes(bits, sizeof(bits)) & 127];
    if (e->valid && memcmp(e->bits, bits, sizeof(bits)) == 0) return e->color;
    const CGFloat parts[4] = {v[0], v[1], v[2], v[3]};
    CGColorRef color = CGColorCreate(srgbSpace(), parts);
    if (e->valid && e->color) CFAutorelease(e->color);
    memcpy(e->bits, bits, sizeof(bits));
    e->color = color;
    e->valid = YES;
    return color;
}

static NSArray *unitGradientLocations(void) {
    static NSArray *locs;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ locs = @[@0.0, @1.0]; });
    return locs;
}

typedef struct { uint64_t bits[8]; __unsafe_unretained NSArray *colors; BOOL valid; } TwoStopEntry;

static NSArray *gradientTwoColors(const double *a, const double *b) {
    static TwoStopEntry cache[64];
    static NSMutableArray *storage;
    if (!storage) storage = [NSMutableArray arrayWithCapacity:64];
    uint64_t bits[8];
    memcpy(bits, a, 4 * sizeof(uint64_t));
    memcpy(bits + 4, b, 4 * sizeof(uint64_t));
    size_t slot = mixBytes(bits, sizeof(bits)) & 63;
    TwoStopEntry *e = &cache[slot];
    if (e->valid && memcmp(e->bits, bits, sizeof(bits)) == 0) return e->colors;
    id pair[2] = {(__bridge id)srgb(a), (__bridge id)srgb(b)};
    NSArray *arr = [NSArray arrayWithObjects:pair count:2];
    if (e->valid && e->colors) {
        NSUInteger idx = [storage indexOfObjectIdenticalTo:e->colors];
        if (idx != NSNotFound) [storage replaceObjectAtIndex:idx withObject:arr];
        else [storage addObject:arr];
    } else {
        [storage addObject:arr];
    }
    memcpy(e->bits, bits, sizeof(bits));
    e->colors = arr;
    e->valid = YES;
    return arr;
}

static CGImageRef bgraImage(NSData *data, size_t width, size_t height) {
    CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)data);
    CGImageRef image = CGImageCreate(width,height,8,32,width*4,srgbSpace(),kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst,provider,NULL,false,kCGRenderingIntentDefault);
    CGDataProviderRelease(provider);
    return image;
}

static CALayer *imageLayer(CGImageRef image, BitmapInfo b, CGFloat assetScale) {
    CALayer *layer = CALayer.layer;
    layer.contents = (__bridge id)image;
    if (b.sliced) layer.contentsScale = assetScale;
    layer.contentsGravity = b.sliced ? kCAGravityResize : kCAGravityResizeAspect;
    layer.contentsCenter = CGRectMake(b.center[0],b.center[1],b.center[2],b.center[3]);
    return layer;
}

static CALayer *decodedLayer(uint64_t handle, uint64_t page, uint32_t element, CGFloat assetScale) {
    if (!handle || !loom_ca_bitmap_info || !loom_picture_read) return nil;
    BitmapInfo b = loom_ca_bitmap_info(handle,page,element,0,0);
    if (!b.width || !b.height || b.width > SIZE_MAX / 4 / b.height) return nil;
    NSMutableData *data = [NSMutableData dataWithLength:b.width * b.height * 4];
    if (!loom_picture_read(handle,data.mutableBytes,data.length)) return nil;
    CGImageRef image = bgraImage(data,b.width,b.height);
    if (!image) return nil;
    CALayer *layer = imageLayer(image,b,assetScale);
    CGImageRelease(image);
    return layer;
}

static CGPathRef shape(CGRect box, const double corners[4], CGFloat inset) {
    box = CGRectInset(box, inset, inset);
    CGFloat x = CGRectGetMinX(box), y = CGRectGetMinY(box), r = CGRectGetMaxX(box), b = CGRectGetMaxY(box);
    CGMutablePathRef path = CGPathCreateMutable();
    if (CGRectIsEmpty(box)) return path;
    CGFloat tl = MAX(0, corners[0] - inset), tr = MAX(0, corners[1] - inset);
    CGFloat br = MAX(0, corners[2] - inset), bl = MAX(0, corners[3] - inset);
    CGPathMoveToPoint(path, NULL, x + tl, y);
    CGPathAddLineToPoint(path, NULL, r - tr, y);
    if (tr > 0) CGPathAddArcToPoint(path, NULL, r, y, r, y + tr, tr);
    CGPathAddLineToPoint(path, NULL, r, b - br);
    if (br > 0) CGPathAddArcToPoint(path, NULL, r, b, r - br, b, br);
    CGPathAddLineToPoint(path, NULL, x + bl, b);
    if (bl > 0) CGPathAddArcToPoint(path, NULL, x, b, x, b - bl, bl);
    CGPathAddLineToPoint(path, NULL, x, y + tl);
    if (tl > 0) CGPathAddArcToPoint(path, NULL, x, y, x + tl, y, tl);
    CGPathCloseSubpath(path);
    return path;
}

static BOOL uniformCorners(const double radii[4], double *radius, CACornerMask *mask) {
    double value = 0;
    CACornerMask bits = 0;
    static const CACornerMask corner[4] = {
        kCALayerMinXMinYCorner, kCALayerMaxXMinYCorner,
        kCALayerMaxXMaxYCorner, kCALayerMinXMaxYCorner
    };
    for (int i = 0; i < 4; ++i) {
        if (radii[i] > 0) {
            if (value > 0 && radii[i] != value) return NO;
            value = radii[i];
            bits |= corner[i];
        }
    }
    *radius = value;
    *mask = value > 0 ? bits : (kCALayerMinXMinYCorner | kCALayerMaxXMinYCorner | kCALayerMinXMaxYCorner | kCALayerMaxXMaxYCorner);
    return YES;
}

static const CACornerMask kAllCorners = kCALayerMinXMinYCorner | kCALayerMaxXMinYCorner | kCALayerMinXMaxYCorner | kCALayerMaxXMaxYCorner;
static const CAEdgeAntialiasingMask kAllEdges = kCALayerLeftEdge | kCALayerRightEdge | kCALayerBottomEdge | kCALayerTopEdge;

enum {
    LoomDirtyOpacity    = 1u << 0,
    LoomDirtyBg         = 1u << 1,
    LoomDirtyBorder     = 1u << 2,
    LoomDirtyCorner     = 1u << 3,
    LoomDirtyClip       = 1u << 4,
    LoomDirtyEdges      = 1u << 5,
    LoomDirtyContents   = 1u << 6,
    LoomDirtyMask       = 1u << 7,
    LoomDirtyShadow     = 1u << 8,
    LoomDirtyTransform  = 1u << 9,
    LoomDirtySublayers  = 1u << 10,
    LoomDirtyUnpoolable = 1u << 11,
    LoomDirtyCapture     = 1u << 12,
    LoomDirtySpinner     = 1u << 13,
    LoomDirtyCheckmark   = 1u << 14
};

@interface NSObject (LoomLayerFilter)
+ (id)filterWithType:(NSString *)type;
@end

@interface LoomDisplayLayer : CALayer {
@public
    uint32_t _dirty;
    uint32_t _poolKind;
    id _kept, _inlineMedia;
    CGRect _mBounds;
    CGPoint _mPos;
    float _mOpacity;
    double _mRadius;
    CACornerMask _mCorners;
    BOOL _mSmooth, _changesText;
    BOOL _mClips;
    CAEdgeAntialiasingMask _mEdges;
    double _mBorderWidth;
    BOOL _mHasBg;
    double _mBgRgba[4];
    BOOL _mHasBorder;
    double _mBorderRgba[4];
    CGFloat _mScale;
    CALayerContentsGravity _mGravity;
    CGRect _mCenter;
    CGRect _mContentsRect;
    NSData *_loops;
}
@end

@implementation LoomDisplayLayer
- (instancetype)init {
    if ((self = [super init])) {
        self.anchorPoint = CGPointZero;
        _mOpacity = 1.0f;
        _mCorners = kAllCorners;
        _mEdges = kAllEdges;
        _mScale = 1.0;
        _mGravity = kCAGravityResize;
        _mCenter = CGRectMake(0, 0, 1, 1);
        _mContentsRect = CGRectMake(0, 0, 1, 1);
    }
    return self;
}
- (id<CAAction>)actionForKey:(NSString *)event { return (id)NSNull.null; }
@end

@class LoomPinGroup;

@interface LoomPinnedLayer : LoomDisplayLayer
@property(nonatomic, weak) LoomPinGroup *group;
@property(nonatomic) BOOL fixed;
@property(nonatomic, strong) NSNumber *pinKey;
@end

@implementation LoomPinnedLayer
@end

@interface LoomPinGroup : LoomDisplayLayer
@property(nonatomic) BOOL regroup;
- (void)order:(NSArray<LoomPinnedLayer *> *)layers;
- (void)slide:(CGFloat)offset;
@end

@implementation LoomPinGroup {
    NSArray<LoomPinnedLayer *> *_order;
    NSMutableArray<LoomDisplayLayer *> *_tracks;
    NSUInteger _used;
    CGFloat _offset;
}

- (void)order:(NSArray<LoomPinnedLayer *> *)layers {
    if ([_order isEqualToArray:layers]) return;
    _order = layers;
    for (LoomPinnedLayer *layer in layers) layer.group = self;
    if (!_tracks) _tracks = [NSMutableArray array];
    while (_tracks.count < (layers.count + 1) / 2) [_tracks addObject:LoomDisplayLayer.layer];
    _regroup = YES;
    [self slide:_offset];
}

- (void)slide:(CGFloat)offset {
    if (_regroup) {
        _regroup = NO;
        _used = 0;
        NSMutableArray *order = [NSMutableArray array];
        for (NSUInteger i = 0; i < _order.count;) {
            if (_order[i].fixed) {
                [order addObject:_order[i++]];
            } else {
                NSUInteger start = i;
                while (i < _order.count && !_order[i].fixed) ++i;
                CALayer *track = _tracks[_used++];
                NSArray *children = [_order subarrayWithRange:NSMakeRange(start, i - start)];
                if (![track.sublayers isEqualToArray:children]) track.sublayers = children;
                [order addObject:track];
            }
        }
        for (NSUInteger i = _used; i < _tracks.count; ++i) {
            if (_tracks[i].sublayers.count) _tracks[i].sublayers = nil;
            [order addObject:_tracks[i]];
        }
        if (![self.sublayers isEqualToArray:order]) self.sublayers = order;
    } else if (_offset == offset) return;
    _offset = offset;
    for (NSUInteger i = 0; i < _used; ++i) {
        CALayer *track = _tracks[i];
        if (track.sublayerTransform.m42 != -offset) track.sublayerTransform = CATransform3DMakeTranslation(0, -offset, 0);
    }
}
@end

@interface LoomProtectedLayer : LoomDisplayLayer
@property (nonatomic, weak) LoomMacDisplay *owner;
- (void)verifyMask;
@end

@implementation LoomProtectedLayer
- (void)verifyMask {
    LoomMacDisplay *display = self.owner;
    self.hidden = !display.protectLayer || !display.protectLayer(self, YES);
}
- (void)setMask:(CALayer *)mask {
    self.hidden = YES;
    [super setMask:mask];
    if (mask) [self verifyMask];
}
@end

@interface LoomDisplayShapeLayer : CAShapeLayer {
@public
    BOOL _usedPath;
    NSData *_loops;
}
@end

@implementation LoomDisplayShapeLayer
- (instancetype)init {
    if ((self = [super init])) {
        self.anchorPoint = CGPointZero;
    }
    return self;
}
- (id<CAAction>)actionForKey:(NSString *)event { return (id)NSNull.null; }
@end

@interface LoomDisplayGradientLayer : CAGradientLayer {
@public
    NSData *_loops;
    BOOL _mBoundSpace;
    BOOL _mTwoStop;
    double _mStopRgba[8];
    BOOL _mUnitLocs;
    CGPoint _mStart;
    CGPoint _mEnd;
    uint32_t _mKind;
    double _mRadius;
    CACornerMask _mCorners;
    BOOL _mSmooth;
    BOOL _mClips;
    BOOL _mHasMask;
}
@end

@implementation LoomDisplayGradientLayer
- (instancetype)init {
    if ((self = [super init])) {
        self.anchorPoint = CGPointZero;
        _mStart = CGPointMake(0.5, 0.0);
        _mEnd = CGPointMake(0.5, 1.0);
        _mKind = 15;
        _mCorners = kAllCorners;
    }
    return self;
}
- (id<CAAction>)actionForKey:(NSString *)event { return (id)NSNull.null; }
@end

static NSMutableArray *retiredObjects;
static BOOL retireScheduled;

static void retireObject(id obj) {
    if (!obj) return;
    if (!retiredObjects) retiredObjects = [NSMutableArray arrayWithCapacity:64];
    [retiredObjects addObject:obj];
    if (!retireScheduled) {
        retireScheduled = YES;
        dispatch_async(dispatch_get_main_queue(), ^{
            retireScheduled = NO;
            [retiredObjects removeAllObjects];
        });
    }
}

static inline void dlSetBoundsPos(LoomDisplayLayer *dl, CGRect bounds, CGPoint pos) {
    if (!CGRectEqualToRect(dl->_mBounds, bounds)) { dl->_mBounds = bounds; dl.bounds = bounds; }
    if (!CGPointEqualToPoint(dl->_mPos, pos)) { dl->_mPos = pos; dl.position = pos; }
}

static inline void dlSetEdges(LoomDisplayLayer *dl, CAEdgeAntialiasingMask edges) {
    if (dl->_mEdges != edges) {
        dl->_mEdges = edges;
        dl.edgeAntialiasingMask = edges;
        if (edges != kAllEdges) dl->_dirty |= LoomDirtyEdges;
        else dl->_dirty &= ~LoomDirtyEdges;
    }
}

static inline void dlSetOpacity(LoomDisplayLayer *dl, float opacity) {
    if (dl->_mOpacity != opacity) {
        dl->_mOpacity = opacity;
        dl.opacity = opacity;
        if (opacity != 1.0f) dl->_dirty |= LoomDirtyOpacity;
        else dl->_dirty &= ~LoomDirtyOpacity;
    }
}

static inline void dlSetClips(LoomDisplayLayer *dl, BOOL clips) {
    if (dl->_mClips != clips) {
        dl->_mClips = clips;
        dl.masksToBounds = clips;
        if (clips) dl->_dirty |= LoomDirtyClip;
        else dl->_dirty &= ~LoomDirtyClip;
    }
}

static inline void dlSetCorners(LoomDisplayLayer *dl, double radius, CACornerMask mask, BOOL smooth) {
    if (dl->_mRadius != radius) {
        dl->_mRadius = radius;
        dl.cornerRadius = radius;
    }
    if (dl->_mCorners != mask) {
        dl->_mCorners = mask;
        dl.maskedCorners = mask;
    }
    if (dl->_mSmooth != smooth) {
        dl->_mSmooth = smooth;
        if (@available(macOS 10.15, *)) {
            dl.cornerCurve = smooth ? kCACornerCurveContinuous : kCACornerCurveCircular;
        }
    }
    if (radius != 0 || mask != kAllCorners || smooth) dl->_dirty |= LoomDirtyCorner;
    else dl->_dirty &= ~LoomDirtyCorner;
}

static inline void dlSetBgRgba(LoomDisplayLayer *dl, BOOL has, const double *rgba) {
    if (!has) {
        if (dl->_mHasBg) {
            dl->_mHasBg = NO;
            dl.backgroundColor = NULL;
            dl->_dirty &= ~LoomDirtyBg;
        }
        return;
    }
    if (dl->_mHasBg && memcmp(dl->_mBgRgba, rgba, 4 * sizeof(double)) == 0) return;
    dl->_mHasBg = YES;
    memcpy(dl->_mBgRgba, rgba, 4 * sizeof(double));
    dl.backgroundColor = srgb(rgba);
    dl->_dirty |= LoomDirtyBg;
}

static inline void dlSetBorderRgba(LoomDisplayLayer *dl, double width, BOOL hasColor, const double *rgba) {
    if (dl->_mBorderWidth != width) {
        dl->_mBorderWidth = width;
        dl.borderWidth = width;
    }
    if (!hasColor) {
        if (dl->_mHasBorder) {
            dl->_mHasBorder = NO;
            dl.borderColor = NULL;
        }
    } else if (!dl->_mHasBorder || memcmp(dl->_mBorderRgba, rgba, 4 * sizeof(double)) != 0) {
        dl->_mHasBorder = YES;
        memcpy(dl->_mBorderRgba, rgba, 4 * sizeof(double));
        dl.borderColor = srgb(rgba);
    }
    if (width != 0 || hasColor) dl->_dirty |= LoomDirtyBorder;
    else dl->_dirty &= ~LoomDirtyBorder;
}

static inline void dlClearMask(LoomDisplayLayer *dl) {
    if (dl->_dirty & LoomDirtyMask) {
        retireObject(dl.mask);
        dl.mask = nil;
        dl->_dirty &= ~LoomDirtyMask;
    }
}

static inline void dlClearContents(LoomDisplayLayer *dl) {
    if (dl->_dirty & LoomDirtyContents) {
        CGRect unit = CGRectMake(0, 0, 1, 1);
        dl.contents = nil;
        if (dl->_mScale != 1.0) { dl->_mScale = 1.0; dl.contentsScale = 1.0; }
        if (dl->_mGravity != kCAGravityResize && ![dl->_mGravity isEqualToString:kCAGravityResize]) {
            dl->_mGravity = kCAGravityResize;
            dl.contentsGravity = kCAGravityResize;
        }
        if (!CGRectEqualToRect(dl->_mCenter, unit)) { dl->_mCenter = unit; dl.contentsCenter = unit; }
        if (!CGRectEqualToRect(dl->_mContentsRect, unit)) { dl->_mContentsRect = unit; dl.contentsRect = unit; }
        dl->_dirty &= ~LoomDirtyContents;
    }
}

static void resetDisplayLayer(LoomDisplayLayer *dl) {
    uint32_t d = dl->_dirty;
    if (d & LoomDirtySublayers) dl.sublayers = nil;
    if (d & LoomDirtyMask) { retireObject(dl.mask); dl.mask = nil; }
    if (d & LoomDirtyOpacity) { dl->_mOpacity = 1.0f; dl.opacity = 1.0f; }
    if (d & LoomDirtyBg) { dl->_mHasBg = NO; dl.backgroundColor = NULL; }
    if (d & LoomDirtyBorder) {
        if (dl->_mBorderWidth != 0) { dl->_mBorderWidth = 0; dl.borderWidth = 0; }
        if (dl->_mHasBorder) { dl->_mHasBorder = NO; dl.borderColor = NULL; }
    }
    if (d & LoomDirtyCorner) {
        if (dl->_mRadius != 0) { dl->_mRadius = 0; dl.cornerRadius = 0; }
        if (dl->_mCorners != kAllCorners) { dl->_mCorners = kAllCorners; dl.maskedCorners = kAllCorners; }
        if (dl->_mSmooth) {
            dl->_mSmooth = NO;
            if (@available(macOS 10.15, *)) dl.cornerCurve = kCACornerCurveCircular;
        }
    }
    if (d & LoomDirtyClip) { dl->_mClips = NO; dl.masksToBounds = NO; }
    if (d & LoomDirtyEdges) { dl->_mEdges = kAllEdges; dl.edgeAntialiasingMask = kAllEdges; }
    if (d & LoomDirtyContents) dlClearContents(dl);
    if (d & LoomDirtyShadow) {
        dl.shadowOpacity = 0;
        dl.shadowPath = NULL;
        dl.shadowColor = NULL;
        dl.shadowRadius = 3;
        dl.shadowOffset = CGSizeMake(0, -3);
    }
    if (d & LoomDirtyTransform) {
        dl.anchorPoint = CGPointZero;
        dl.doubleSided = YES;
        dl.zPosition = 0;
        dl.transform = CATransform3DIdentity;
    }
    dl->_dirty = 0;
    dl->_poolKind = 0;
}

static void applyCorners(CALayer *layer, double radius, CACornerMask mask, BOOL smooth) {
    layer.cornerRadius = radius;
    layer.maskedCorners = mask;
    if (@available(macOS 10.15, *)) {
        layer.cornerCurve = smooth ? kCACornerCurveContinuous : kCACornerCurveCircular;
    }
}

typedef struct {
    uint64_t key[11];
    CGImageRef image;
    BOOL valid;
} DrawnBoxCacheEntry;

static void paintDrawnBox(CALayer *layer, LoomDisplayLayer *dl, CGRect bounds, const double radii[4], const double colorRgba[4], CGFloat scale) {
    CGFloat w = ceil(bounds.size.width * scale), h = ceil(bounds.size.height * scale);
    if (dl) {
        dlSetBgRgba(dl, NO, NULL);
        dlClearMask(dl);
        dlSetCorners(dl, 0, kAllCorners, NO);
        dlSetClips(dl, YES);
    } else {
        layer.backgroundColor = NULL;
        layer.mask = nil;
        applyCorners(layer, 0, kAllCorners, NO);
    }
    if (!isfinite(w) || !isfinite(h) || w < 1 || h < 1 || w > 8192 || h > 8192) {
        layer.contents = nil;
        return;
    }
    size_t pw = (size_t)w, ph = (size_t)h;
    if (pw > 16777216 / ph) {
        layer.contents = nil;
        return;
    }
    CGImageRef image = NULL;
    BOOL cacheable = pw <= 512 && ph <= 512;
    DrawnBoxCacheEntry *slot = NULL;
    uint64_t key[11];
    if (cacheable) {
        static DrawnBoxCacheEntry cache[64];
        double dscale = scale;
        key[0] = (uint64_t)pw;
        key[1] = (uint64_t)ph;
        memcpy(&key[2], &dscale, sizeof(uint64_t));
        memcpy(&key[3], radii, 4 * sizeof(uint64_t));
        memcpy(&key[7], colorRgba, 4 * sizeof(uint64_t));
        slot = &cache[mixBytes(key, sizeof(key)) & 63];
        if (slot->valid && memcmp(slot->key, key, sizeof(key)) == 0) image = slot->image;
    }
    BOOL owned = NO;
    if (!image) {
        CGContextRef ctx = CGBitmapContextCreate(NULL, pw + 2, ph + 2, 8, (pw + 2) * 4, srgbSpace(), kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
        if (!ctx) {
            layer.contents = nil;
            return;
        }
        CGContextTranslateCTM(ctx, 1, 1);
        CGContextScaleCTM(ctx, scale, scale);
        CGContextTranslateCTM(ctx, 0, bounds.size.height);
        CGContextScaleCTM(ctx, 1, -1);
        CGPathRef path = shape((CGRect){CGPointZero, bounds.size}, radii, 0);
        CGContextAddPath(ctx, path);
        CGPathRelease(path);
        CGContextClip(ctx);
        CGContextSetFillColorWithColor(ctx, srgb(colorRgba));
        CGContextFillRect(ctx, (CGRect){CGPointZero, bounds.size});
        image = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (slot && image) {
            if (slot->valid && slot->image) { retireObject((__bridge id)slot->image); CGImageRelease(slot->image); }
            memcpy(slot->key, key, sizeof(key));
            slot->image = image;
            slot->valid = YES;
        } else {
            owned = YES;
        }
    }
    layer.contents = (__bridge id)image;
    if (owned && image) CGImageRelease(image);
    CGRect crect = CGRectMake(1.0 / (pw + 2), 1.0 / (ph + 2), (CGFloat)pw / (pw + 2), (CGFloat)ph / (ph + 2));
    if (dl) {
        if (dl->_mScale != scale) { dl->_mScale = scale; dl.contentsScale = scale; }
        if (!CGRectEqualToRect(dl->_mContentsRect, crect)) { dl->_mContentsRect = crect; dl.contentsRect = crect; }
        if (dl->_mGravity != kCAGravityLeft && ![dl->_mGravity isEqualToString:kCAGravityLeft]) { dl->_mGravity = kCAGravityLeft; dl.contentsGravity = kCAGravityLeft; }
        dl->_dirty |= LoomDirtyContents;
    } else {
        layer.contentsScale = scale;
        layer.contentsRect = crect;
        layer.contentsGravity = kCAGravityLeft;
        layer.masksToBounds = YES;
    }
}

typedef struct {
    uint64_t key[11];
    CGImageRef image;
    BOOL valid;
} SliderKnobCacheEntry;

static void paintSliderKnob(CALayer *layer, CGRect bounds, const LayerStyle *s) {
    BOOL padded = (s->flags & 1) != 0;
    CGFloat scale = MAX(1.0, s->args[5]);
    CGFloat d = padded ? s->args[0] : bounds.size.width;
    CGFloat w = ceil(bounds.size.width * scale), h = ceil(bounds.size.height * scale);
    layer.backgroundColor = NULL;
    layer.cornerRadius = 0;
    layer.borderWidth = 0;
    layer.borderColor = NULL;
    layer.mask = nil;
    if (!isfinite(w) || !isfinite(h) || w < 1 || h < 1 || w > 1024 || h > 1024) {
        layer.contents = nil;
        return;
    }
    size_t width = (size_t)w, height = (size_t)h;
    static SliderKnobCacheEntry cache[32];
    uint64_t key[11];
    double dd = d, dscale = scale;
    key[0] = width | (height << 12) | ((uint64_t)padded << 24);
    memcpy(&key[1], &dd, sizeof(uint64_t));
    memcpy(&key[2], &dscale, sizeof(uint64_t));
    memcpy(&key[3], s->color, 4 * sizeof(uint64_t));
    memcpy(&key[7], s->args, 4 * sizeof(uint64_t));
    SliderKnobCacheEntry *slot = &cache[mixBytes(key, sizeof(key)) & 31];
    CGImageRef image = (slot->valid && memcmp(slot->key, key, sizeof(key)) == 0) ? slot->image : NULL;
    if (!image) {
        CGContextRef ctx = CGBitmapContextCreate(NULL, width, height, 8, width * 4, srgbSpace(), kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
        if (!ctx) {
            layer.contents = nil;
            return;
        }
        CGContextScaleCTM(ctx, scale, scale);
        if (padded) {
            CGFloat left = s->args[2], right = s->args[3];
            CGContextClipToRect(ctx, CGRectMake(left, 0, MAX(0, bounds.size.width - left - right), bounds.size.height));
            CGContextSetShadowWithColor(ctx, CGSizeMake(0, -0.5 * scale), 1.5 * scale, srgb((double[]){0, 0, 0, 0.5}));
            CGContextSetFillColorWithColor(ctx, srgb(s->color));
            CGContextFillEllipseInRect(ctx, CGRectMake(3 + s->args[1] / scale, 3, d, d));
        } else {
            CGRect rect = CGRectMake(0, 0, d, d);
            CGContextSetFillColorWithColor(ctx, srgb(s->color));
            CGContextFillEllipseInRect(ctx, rect);
            CGContextSetFillColorWithColor(ctx, srgb(s->args));
            CGContextFillEllipseInRect(ctx, CGRectInset(rect, 1, 1));
        }
        image = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (image) {
            if (slot->valid && slot->image) { retireObject((__bridge id)slot->image); CGImageRelease(slot->image); }
            memcpy(slot->key, key, sizeof(key));
            slot->image = image;
            slot->valid = YES;
        }
    }
    layer.contents = (__bridge id)image;
    layer.contentsScale = scale;
}

typedef struct {
    uint64_t key[2];
    CGImageRef image;
    BOOL valid;
} ShimmerCornerEntry;

static CGImageRef shimmerCornerImage(CGFloat radius, CGFloat scale) {
    CGFloat r = radius * scale;
    if (!isfinite(r) || r <= 0 || r > 512) return NULL;
    static ShimmerCornerEntry cache[32];
    uint64_t key[2];
    double dr = radius, ds = scale;
    memcpy(&key[0], &dr, sizeof(uint64_t));
    memcpy(&key[1], &ds, sizeof(uint64_t));
    ShimmerCornerEntry *slot = &cache[mixBytes(key, sizeof(key)) & 31];
    if (slot->valid && memcmp(slot->key, key, sizeof(key)) == 0) return CGImageRetain(slot->image);
    size_t c = (size_t)ceil(r);
    size_t side = 2 * c + 1;
    CGContextRef ctx = CGBitmapContextCreate(NULL, side, side, 8, side * 4, srgbSpace(), kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    if (!ctx) return NULL;
    CGRect rect = CGRectMake(0, 0, side, side);
    CGContextClearRect(ctx, rect);
    CGContextSetRGBFillColor(ctx, 0, 0, 0, 1);
    CGPathRef path = CGPathCreateWithRoundedRect(rect, r, r, NULL);
    CGContextAddPath(ctx, path);
    CGPathRelease(path);
    CGContextFillPath(ctx);
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (image) {
        if (slot->valid && slot->image) { retireObject((__bridge id)slot->image); CGImageRelease(slot->image); }
        memcpy(slot->key, key, sizeof(key));
        slot->image = CGImageRetain(image);
        slot->valid = YES;
    }
    return image;
}

typedef struct {
    uint64_t key[10];
    CGImageRef image;
    BOOL valid;
} ShimmerBandEntry;

static CGImageRef shimmerBandImage(const double fillRgba[4], const double shineRgba[4], CGFloat band, BOOL vertical) {
    if (!isfinite(band) || band <= 0 || band > (16777216.0 / 16.0)) return NULL;
    static ShimmerBandEntry cache[32];
    uint64_t key[10];
    double db = band;
    memcpy(&key[0], fillRgba, 4 * sizeof(uint64_t));
    memcpy(&key[4], shineRgba, 4 * sizeof(uint64_t));
    memcpy(&key[8], &db, sizeof(uint64_t));
    key[9] = vertical ? 1 : 0;
    ShimmerBandEntry *slot = &cache[mixBytes(key, sizeof(key)) & 31];
    if (slot->valid && memcmp(slot->key, key, sizeof(key)) == 0) return CGImageRetain(slot->image);
    CGSize size = vertical ? CGSizeMake(16, band) : CGSizeMake(band, 16);
    size_t w = (size_t)ceil(size.width), h = (size_t)ceil(size.height);
    CGColorSpaceRef space = srgbSpace();
    CGContextRef ctx = CGBitmapContextCreate(NULL, w, h, 8, w * 4, space, kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    if (!ctx) return NULL;
    CGRect rect = (CGRect){CGPointZero, size};
    CGContextTranslateCTM(ctx, 0, size.height);
    CGContextScaleCTM(ctx, 1, -1);
    CGContextClearRect(ctx, rect);
    CGContextSetFillColorWithColor(ctx, srgb(fillRgba));
    CGContextFillRect(ctx, rect);
    CGContextClipToRect(ctx, rect);
    CGColorRef shine = srgb(shineRgba);
    double clearRgba[4] = {shineRgba[0], shineRgba[1], shineRgba[2], 0.0};
    CGColorRef clear = srgb(clearRgba);
    const CGFloat locs[3] = {0, 0.5, 1};
    id cols[3] = {(__bridge id)clear, (__bridge id)shine, (__bridge id)clear};
    NSArray *colors = [NSArray arrayWithObjects:cols count:3];
    CGGradientRef gradient = CGGradientCreateWithColors(space, (__bridge CFArrayRef)colors, locs);
    CGContextDrawLinearGradient(ctx, gradient, CGPointZero, vertical ? CGPointMake(0, size.height) : CGPointMake(size.width, 0), 0);
    CGGradientRelease(gradient);
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (image && w <= 2048 && h <= 2048) {
        if (slot->valid && slot->image) { retireObject((__bridge id)slot->image); CGImageRelease(slot->image); }
        memcpy(slot->key, key, sizeof(key));
        slot->image = CGImageRetain(image);
        slot->valid = YES;
    }
    return image;
}

static void clipSurface(CALayer *layer, CGRect bounds, const LayerStyle *s) {
    double radius = 0;
    CACornerMask mask = kCALayerMinXMinYCorner | kCALayerMaxXMinYCorner | kCALayerMinXMaxYCorner | kCALayerMaxXMaxYCorner;
    if (uniformCorners(s->radii, &radius, &mask) && !((s->flags & 8) && radius > 0)) {
        layer.mask = nil;
        applyCorners(layer, radius, mask, (s->flags & 1) != 0);
        layer.masksToBounds = radius > 0;
    } else {
        CAShapeLayer *shapeMask = CAShapeLayer.layer;
        CGPathRef path = shape(bounds, s->radii, 0);
        shapeMask.frame = bounds;
        shapeMask.path = path;
        CGPathRelease(path);
        applyCorners(layer, 0, kCALayerMinXMinYCorner | kCALayerMaxXMinYCorner | kCALayerMinXMaxYCorner | kCALayerMaxXMaxYCorner, NO);
        layer.masksToBounds = NO;
        layer.mask = shapeMask;
    }
}

static void castShadow(CALayer *layer, CGRect bounds, const LayerStyle *s, const double *cast, BOOL outlined) {
    const double opaque[4] = {s->color[0], s->color[1], s->color[2], 1.0};
    layer.shadowColor = srgb(opaque);
    layer.shadowOpacity = s->color[3];
    layer.shadowOffset = CGSizeMake(cast[0],cast[1]);
    layer.shadowRadius = cast[2];
    if (outlined) {
        CGPathRef path;
        double radius = 0;
        CACornerMask mask = kAllCorners;
        if (!(s->flags & 2) && CGRectGetWidth(bounds) > 0 && CGRectGetHeight(bounds) > 0
            && uniformCorners(s->radii, &radius, &mask) && mask == kAllCorners) {
            CGFloat r = MAX(0, MIN(radius, MIN(CGRectGetWidth(bounds), CGRectGetHeight(bounds)) / 2));
            path = CGPathCreateWithRoundedRect(bounds, r, r, NULL);
        } else {
            path = shape(bounds,s->radii,0);
        }
        layer.shadowPath = path; CGPathRelease(path);
    }
}

static const uint32_t shaderGroup = 41;
static const uint32_t displacementGroup = 44;
static const uint32_t wallpaperPattern = 42;
static const uint32_t rowPinned = 43;
static const uint32_t pinScroll = 52;
static const uint32_t particleImage = 45;
static CGPathRef displayPath(const LayerStyle *s, const uint8_t *bytes, size_t length, NSMutableArray **outDash) {
    const double (*rows)[7] = (const double (*)[7])bytes;
    if (length == sizeof(*rows) && rows[0][0] == 8) {
        const double *p = rows[0];
        return CGPathCreateWithRoundedRect(CGRectMake(p[1],p[2],p[3],p[4]),p[5],p[6],NULL);
    }
    CGMutablePathRef path = CGPathCreateMutable();
    CGMutablePathRef outline = NULL;
    NSMutableArray *dash = nil;
    for (size_t i = 0; i < length / sizeof(*rows); ++i) {
        const double *p = rows[i];
        if (p[0] == 7) break;
        switch ((unsigned)p[0]) {
            case 0: CGPathMoveToPoint(path,NULL,p[1],p[2]); break;
            case 1: CGPathAddLineToPoint(path,NULL,p[1],p[2]); break;
            case 2: CGPathAddQuadCurveToPoint(path,NULL,p[1],p[2],p[3],p[4]); break;
            case 3: CGPathAddCurveToPoint(path,NULL,p[1],p[2],p[3],p[4],p[5],p[6]); break;
            case 4: CGPathCloseSubpath(path); break;
            case 9: CGPathAddArc(path,NULL,p[1],p[2],p[3],p[4],p[5],p[6] != 0); break;
            case 5: if (!dash) dash = [NSMutableArray new]; [dash addObject:@(p[1])]; break;
            case 6: {
                if (!outline) outline = CGPathCreateMutable();
                CGPathRef edge = CGPathCreateCopyByStrokingPath(path,NULL,p[1],(CGLineCap)((s->flags >> 4) & 3),(CGLineJoin)((s->flags >> 6) & 3),10);
                if (edge) {
                    CGPathAddPath(outline,NULL,edge);
                    CGPathRelease(edge);
                }
                break;
            }
        }
    }
    if (outline) {
        CGPathRelease(path);
        path = outline;
    }
    if (outDash) *outDash = dash;
    return path;
}

static const uint32_t vectorBitmap = 49, heldRow = 50, captureGroup = 51;

static CGImageRef rasterShape(const LayerStyle *s, const uint8_t *bytes, size_t length) {
    double width = s->frame[2], height = s->frame[3], scale = s->args[5];
    double pw = ceil(width * scale), ph = ceil(height * scale);
    if (!(pw >= 1 && pw <= 2048 && ph >= 1 && ph <= 2048)) return NULL;
    static NSCache<NSData *,id> *cache;
    NSMutableData *key = nil;
    if (length <= 16384 && pw * ph <= 384 * 1024) {
        if (!cache) {
            cache = [NSCache new];
            cache.countLimit = 64;
            cache.totalCostLimit = 3 * 1024 * 1024;
        }
        LayerStyle k = *s;
        k.frame[0] = k.frame[1] = k.shift[0] = k.shift[1] = 0;
        key = [NSMutableData dataWithBytes:&k length:sizeof(k)];
        [key appendBytes:bytes length:length];
        id hit = [cache objectForKey:key];
        if (hit) return CGImageRetain((__bridge CGImageRef)hit);
    }
    CGContextRef ctx = CGBitmapContextCreate(NULL, pw, ph, 8, (size_t)pw * 4, srgbSpace(), kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    if (!ctx) return NULL;
    CGContextTranslateCTM(ctx, 0, ph);
    CGContextScaleCTM(ctx, pw / width, -ph / height);
    CGPathRef path = displayPath(s, bytes, length, NULL);
    CGContextAddPath(ctx, path);
    CGPathRelease(path);
    BOOL fill = s->flags & 4, stroke = s->flags & 8, evenOdd = s->flags & 2;
    if (fill) CGContextSetFillColorWithColor(ctx, srgb(s->color));
    if (stroke) {
        CGContextSetStrokeColorWithColor(ctx, srgb(s->radii));
        CGContextSetLineWidth(ctx, s->args[0]);
        CGContextSetLineCap(ctx, (CGLineCap)((s->flags >> 4) & 3));
        CGContextSetLineJoin(ctx, (CGLineJoin)((s->flags >> 6) & 3));
        CGContextSetMiterLimit(ctx, s->args[4]);
    }
    if (fill && stroke) CGContextDrawPath(ctx, evenOdd ? kCGPathEOFillStroke : kCGPathFillStroke);
    else if (fill) CGContextDrawPath(ctx, evenOdd ? kCGPathEOFill : kCGPathFill);
    else if (stroke) CGContextStrokePath(ctx);
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (key && image) [cache setObject:(__bridge id)image forKey:key cost:(NSUInteger)(pw * ph * 4) + key.length];
    return image;
}

static const uint32_t finAnimation = 47;
static const uint32_t rotatingArc = 48;

static CABasicAnimation *arcTrack(NSString *path, double from, double to, double duration) {
    CABasicAnimation *a = [CABasicAnimation animationWithKeyPath:path];
    a.fromValue = @(from);
    a.toValue = @(to);
    a.duration = duration;
    return a;
}

@interface LoomArcLayer : CAShapeLayer
@property (nonatomic, strong) CAAnimation *turn;
@property (nonatomic, strong) CAAnimation *sweep;
@end

@implementation LoomArcLayer
@end

static void updateArc(CALayer *layer, const LayerStyle *s, NSHashTable<LoomArcLayer *> *arcs) {
    LoomArcLayer *shape = (LoomArcLayer *)layer.sublayers.firstObject;
    BOOL fresh = !shape;
    if (fresh) {
        shape = LoomArcLayer.layer;
        [arcs addObject:shape];
        shape.fillColor = nil;
        shape.lineCap = kCALineCapRound;
        shape.strokeEnd = 0;
        [layer addSublayer:shape];
    }
    CGRect bounds = layer.bounds;
    shape.strokeColor = srgb(s->color);
    if (fresh || !CGRectEqualToRect(shape.bounds, bounds) || shape.lineWidth != s->args[1] ||
        fabs(CGPathGetBoundingBox(shape.path).size.width - 2 * s->args[0]) > 1e-6) {
        shape.bounds = bounds;
        shape.position = CGPointMake(CGRectGetMidX(bounds), CGRectGetMidY(bounds));
        shape.lineWidth = s->args[1];
        CGMutablePathRef path = CGPathCreateMutable();
        CGPathAddArc(path, NULL, shape.position.x, shape.position.y, s->args[0], -M_PI_2, 3 * M_PI_2, false);
        shape.path = path;
        CGPathRelease(path);
    }
    shape.contentsScale = s->args[5];
    double now = [layer convertTime:CACurrentMediaTime() fromLayer:nil];
    if (![shape animationForKey:@"progressRotation"]) {
        CABasicAnimation *a = arcTrack(@"transform.rotation.z", s->radii[0], s->radii[1], s->radii[2]);
        a.repeatCount = HUGE_VALF;
        a.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionLinear];
        a.beginTime = now;
        shape.turn = a;
        [shape addAnimation:a forKey:@"progressRotation"];
    }
    if (s->args[2] < 0) {
        if ([shape animationForKey:@"progressIndefinite"]) return;
        [shape removeAnimationForKey:@"progressDeterminate"];
        shape.strokeEnd = 0;
        CABasicAnimation *grow = arcTrack(@"strokeEnd", 0, 1, s->radii[3]);
        grow.fillMode = kCAFillModeForwards;
        CABasicAnimation *shrink = arcTrack(@"strokeStart", 0, 1, s->radii[3]);
        shrink.beginTime = grow.duration;
        shrink.fillMode = kCAFillModeBackwards;
        CAAnimationGroup *group = CAAnimationGroup.animation;
        group.animations = @[grow, shrink];
        group.duration = grow.duration + shrink.duration;
        group.repeatCount = HUGE_VALF;
        group.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseInEaseOut];
        group.beginTime = now;
        shape.sweep = group;
        [shape addAnimation:group forKey:@"progressIndefinite"];
    } else {
        if (!fresh && shape.strokeEnd == s->args[2] && !shape.sweep) return;
        shape.sweep = nil;
        [shape removeAnimationForKey:@"progressIndefinite"];
        shape.strokeEnd = s->args[2];
        CABasicAnimation *a = arcTrack(@"strokeEnd", s->args[3], s->args[2], s->args[4]);
        a.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseInEaseOut];
        [shape addAnimation:a forKey:@"progressDeterminate"];
    }
}


static CAKeyframeAnimation *finCycle(const LayerStyle *s, const uint8_t *bytes, size_t length) {
    NSUInteger count = s->flags;
    if (!count || count > 64 || length != count * sizeof(double)) return nil;
    CGFloat w = s->frame[2], h = s->frame[3], scale = s->args[5];
    CGFloat pw = ceil(w * scale), ph = ceil(h * scale);
    if (!(pw >= 1 && ph >= 1 && pw <= 8192 && ph <= 8192 && pw * ph <= 4096 * 4096)) return nil;
    static NSCache *cycles;
    if (!cycles) {
        cycles = [[NSCache alloc] init];
        cycles.countLimit = 16;
        cycles.totalCostLimit = 4 * 1024 * 1024;
    }
    const double key[] = { w, h, scale, s->color[0], s->color[1], s->color[2] };
    NSData *token = [NSData dataWithBytes:key length:sizeof(key)];
    CAKeyframeAnimation *cycle = [cycles objectForKey:token];
    if (cycle) return cycle;
    const double *alpha = (const double *)bytes;
    NSMutableArray *frames = [NSMutableArray arrayWithCapacity:count];
    NSMutableArray *times = [NSMutableArray arrayWithCapacity:count + 1];
    for (NSUInteger phase = 0; phase < count; ++phase) {
        CGContextRef ctx = CGBitmapContextCreate(NULL, pw, ph, 8, 0, srgbSpace(), kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
        if (!ctx) return nil;
        CGContextScaleCTM(ctx, scale, scale);
        CGContextTranslateCTM(ctx, 0, h);
        CGContextScaleCTM(ctx, 1, -1);
        CGContextTranslateCTM(ctx, w / 2, h / 2);
        CGContextSetLineWidth(ctx, s->args[2]);
        CGContextSetLineCap(ctx, kCGLineCapRound);
        CGContextSetLineJoin(ctx, kCGLineJoinRound);
        for (NSUInteger i = 0; i < count; ++i) {
            double rgba[] = { s->color[0], s->color[1], s->color[2], alpha[(phase + count - i) % count] };
            CGContextSetStrokeColorWithColor(ctx, srgb(rgba));
            CGContextMoveToPoint(ctx, 0, s->args[0]);
            CGContextAddLineToPoint(ctx, 0, s->args[1]);
            CGContextClosePath(ctx);
            CGContextStrokePath(ctx);
            CGContextRotateCTM(ctx, s->args[3]);
        }
        CGImageRef image = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!image) return nil;
        [frames addObject:CFBridgingRelease(image)];
        [times addObject:@((double)phase / count)];
    }
    [times addObject:@1];
    cycle = [CAKeyframeAnimation animationWithKeyPath:@"contents"];
    cycle.values = frames;
    cycle.keyTimes = times;
    cycle.calculationMode = kCAAnimationDiscrete;
    cycle.duration = s->args[4] * count;
    cycle.repeatCount = HUGE_VALF;
    cycle.removedOnCompletion = NO;
    if (@available(macOS 12.0, *)) {
        float fps = 1 / s->args[4];
        cycle.preferredFrameRateRange = CAFrameRateRangeMake(fps, fps, fps);
    }
    [cycles setObject:cycle forKey:token cost:pw * ph * 4 * count];
    return cycle;
}

static NSUInteger frameDepth;
static BOOL beganFrame;

@interface LoomMacImagePaint : NSObject {
@public
    CGImageRef _image;
    id _overlay;
    CGFloat _overlayScale;
    NSInteger _job;
    LoomMacLayerPaint _paint;
    CAShapeLayer *_reveal;
    LoomMacRevealPaths _paths;
    id (^_mount)(CALayer *, id, uint32_t);
    CGFloat _scale;
    CALayerContentsGravity _gravity;
    BOOL _clips, _antialiased;
    CGRect _center;
}
@end
@implementation LoomMacImagePaint
- (void)dealloc { if (_image) CGImageRelease(_image); }
@end

static NSMutableArray<LoomMacImagePaint *> *paintPool;

static LoomMacImagePaint *takePaint(void) {
    if (paintPool.count) {
        LoomMacImagePaint *p = paintPool.lastObject;
        [paintPool removeLastObject];
        return p;
    }
    return [LoomMacImagePaint new];
}

static void recyclePaint(const void *key, const void *value, void *context) {
    (void)key; (void)context;
    id obj = (__bridge id)value;
    if ([obj isKindOfClass:LoomMacImagePaint.class]) {
        LoomMacImagePaint *p = obj;
        if (p->_image) { CGImageRelease(p->_image); p->_image = NULL; }
        p->_overlay = nil;
        p->_overlayScale = 0;
        p->_gravity = nil;
        p->_paint = nil;
        p->_mount = nil;
        p->_reveal = nil;
        p->_paths = nil;
        p->_job = -1;
        if (!paintPool) paintPool = [NSMutableArray arrayWithCapacity:64];
        if (paintPool.count < 256) [paintPool addObject:p];
    }
}

id LoomMacPaintImage(CGImageRef image, CGFloat scale, CALayerContentsGravity gravity, BOOL clips, CGRect center, BOOL antialiased) {
    LoomMacImagePaint *p = takePaint();
    p->_image = image ? CGImageRetain(image) : NULL;
    p->_job = -1;
    p->_scale = scale;
    p->_gravity = gravity;
    p->_clips = clips;
    p->_center = center;
    p->_antialiased = antialiased;
    return p;
}

static id smoothedLine(NSString *text, CGSize size, const LayerStyle *s) {
    CGFloat scale = s->args[5], inset = s->args[3], limit = MAX(0, size.width - s->args[4]);
    CGFloat w = ceil(size.width * scale), h = ceil(size.height * scale);
    if (!text.length || !(w > 0 && w <= 16384 && h > 0 && h <= 512 && scale > 0)) return nil;
    static NSCache<NSArray *, id> *cache;
    if (!cache) {
        cache = [NSCache new];
        cache.countLimit = 64;
        cache.totalCostLimit = 2 * 1024 * 1024;
    }
    id color = (__bridge id)srgb(s->color);
    NSArray *key = @[text, @(s->args[0]), @(s->args[1]), color, @(limit), @(h), @(w), @(inset), @(scale)];
    id cached = [cache objectForKey:key];
    if (cached) return LoomMacPaintImage((__bridge CGImageRef)cached, scale, kCAGravityCenter, false, CGRectMake(0, 0, 1, 1), true);
    NSDictionary *attributes = @{NSFontAttributeName:[NSFont systemFontOfSize:s->args[0] weight:s->args[1]],
        (__bridge NSString *)kCTForegroundColorAttributeName:color};
    CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:text attributes:attributes]);
    if (CTLineGetTypographicBounds(line, NULL, NULL, NULL) > limit) {
        CTLineRef token = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:@"…" attributes:attributes]);
        CTLineRef shortLine = CTLineCreateTruncatedLine(line, limit, kCTLineTruncationEnd, token);
        CFRelease(line);
        line = shortLine ?: token;
        if (shortLine) CFRelease(token);
    }
    CGContextRef ctx = CGBitmapContextCreate(NULL, w, h, 8, 0, srgbSpace(), kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    if (!ctx) { CFRelease(line); return nil; }
    CGFloat ascent;
    CTLineGetTypographicBounds(line, &ascent, NULL, NULL);
    CGContextSetShouldSmoothFonts(ctx, true);
    CGContextTranslateCTM(ctx, 0, h);
    CGContextScaleCTM(ctx, scale, scale);
    CGContextSetTextPosition(ctx, inset, -ceil(ascent) - inset);
    CTLineDraw(line, ctx);
    CFRelease(line);
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) return nil;
    size_t cost = CGImageGetBytesPerRow(image) * CGImageGetHeight(image) + 2 * text.length;
    if (cost <= cache.totalCostLimit) [cache setObject:(__bridge id)image forKey:key cost:cost];
    id paint = LoomMacPaintImage(image, scale, kCAGravityCenter, false, CGRectMake(0, 0, 1, 1), true);
    CGImageRelease(image);
    return paint;
}

id LoomMacPaintPair(CGImageRef image, CGFloat scale, CGImageRef overlay, CGFloat overlayScale) {
    LoomMacImagePaint *p = LoomMacPaintImage(image, scale, kCAGravityCenter, NO, CGRectMake(0, 0, 1, 1), NO);
    p->_overlay = (__bridge id)overlay;
    p->_overlayScale = overlayScale;
    return p;
}

static void releasePaint(LoomDisplayLayer *dl) {
    if (dl->_dirty & LoomDirtyCheckmark) {
        CALayer *mark = dl->_kept;
        [mark removeAllAnimations];
        mark.opacity = 0;
        mark.contents = nil;
        [mark removeFromSuperlayer];
        dl->_dirty &= ~LoomDirtyCheckmark;
    }
    dl->_kept = nil;
}

static void updateCheckmark(CALayer *layer, LoomMacImagePaint *paint, BOOL selected) {
    CALayer *mark = layer.sublayers.firstObject;
    BOOL added = !mark;
    if (added) {
        mark = CALayer.layer;
        mark.contentsGravity = kCAGravityCenter;
        [layer addSublayer:mark];
    }
    mark.contents = paint->_overlay;
    mark.contentsScale = paint->_overlayScale;
    mark.bounds = layer.bounds;
    mark.position = CGPointMake(CGRectGetMidX(layer.bounds), CGRectGetMidY(layer.bounds));
    CGFloat scale = mark.contentsScale;
    CGImageRef image = (__bridge CGImageRef)mark.contents;
    CGFloat x = (image ? CGImageGetWidth(image) : mark.bounds.size.width * scale) / 2.;
    CGFloat y = (image ? CGImageGetHeight(image) : mark.bounds.size.height * scale) / 2.;
    CATransform3D target = CATransform3DIdentity;
    if (!selected) {
        target = CATransform3DMakeScale(0.2, 0.2, 1);
        target.m41 = (floor(x) - x) * (1 - 0.2) / scale;
        target.m42 = (floor(y) - y) * (1 - 0.2) / scale;
    }
    mark.opacity = selected;
    mark.transform = target;
}

id LoomMacPaintDeferred(NSInteger job, CGFloat scale, CALayerContentsGravity gravity) {
    LoomMacImagePaint *p = takePaint();
    p->_image = NULL;
    p->_job = job;
    p->_scale = scale;
    p->_gravity = gravity;
    p->_clips = NO;
    p->_center = CGRectMake(0, 0, 1, 1);
    p->_antialiased = YES;
    return p;
}

id LoomMacRevealText(id ink, CAShapeLayer *mask, LoomMacRevealPaths paths) {
    LoomMacImagePaint *p = ink;
    p->_reveal = mask;
    p->_paths = paths;
    return ink;
}

static void revealText(LoomMacDisplay *display, LoomDisplayLayer *layer, LoomMacImagePaint *paint, const LayerStyle *s) {
    dlClearMask(layer);
    CAShapeLayer *mask = paint->_reveal;
    if (!mask) return;
    NSInteger from = s->args[3], to = s->args[4], step = MAX(1, -s->args[2]);
    NSMutableArray<NSNumber *> *counts = [NSMutableArray array];
    for (NSInteger at = from; at != to && counts.count < 512; at += from < to ? step : -step) {
        if (from < to ? at > to : at < to) break;
        [counts addObject:@(at)];
    }
    [counts addObject:@(to)];
    NSArray *paths = paint->_paths(counts);
    if (!paths.count) return;
    mask.frame = layer.bounds;
    mask.path = (__bridge CGPathRef)paths.lastObject;
    layer.mask = mask;
    layer->_dirty |= LoomDirtyMask;
    if (paths.count < 2 || s->radii[2] <= 0) return;
    CAKeyframeAnimation *play = [CAKeyframeAnimation animationWithKeyPath:@"path"];
    play.values = paths;
    play.calculationMode = kCAAnimationDiscrete;
    play.beginTime = [layer convertTime:CACurrentMediaTime() + (s->radii[1] - NSDate.date.timeIntervalSince1970) fromLayer:nil];
    play.duration = s->radii[2];
    play.autoreverses = (s->flags & (1 << 15)) != 0;
    play.repeatCount = s->radii[3];
    play.fillMode = kCAFillModeBoth;
    play.removedOnCompletion = NO;
    [mask addAnimation:play forKey:@"loom.kf.reveal"];
    if (display.loopChanged) display.loopChanged(mask, YES);
}

id LoomMacTextMedia(id ink, CGSize measured, BOOL smooth, LoomMacInlineBinding mount) {
    LoomMacImagePaint *p = ink;
    p->_mount = ^id(CALayer *layer, id kept, uint32_t align) {
        CGSize size = layer.bounds.size;
        double spare = size.width - measured.width;
        double x = align == 2 ? spare : align == 1 ? (smooth ? spare / 2 : round(spare / 2)) : 0;
        double y = round((size.height - measured.height) / 2);
        return mount(layer, kept, CGPointMake(MAX(0, x), MAX(0, y)));
    };
    return p;
}

id LoomMacKeptPaint(CALayer *layer) {
    return [layer isKindOfClass:LoomDisplayLayer.class] ? ((LoomDisplayLayer *)layer)->_kept : nil;
}

id LoomMacKeptMedia(CALayer *layer) {
    return [layer isKindOfClass:LoomDisplayLayer.class] ? ((LoomDisplayLayer *)layer)->_inlineMedia : nil;
}

id LoomMacPaintGrown(CGFloat scale, CALayerContentsGravity gravity, BOOL clips, LoomMacLayerPaint paint) {
    LoomMacImagePaint *p = LoomMacPaintDeferred(-1, scale, gravity);
    p->_clips = clips;
    p->_paint = paint;
    return p;
}

@implementation LoomMacDisplay {
    uint64_t _handle, _presentingPage;
    LoomMacDisplay *_panel;
    BOOL _enabled;
    CALayer *_root;
    CALayer *_lowerRoot;
    CALayer *_upperRoot, *_liftRoot;
    CFMutableDictionaryRef _layers;
    CFMutableDictionaryRef _prepared;
    CFMutableDictionaryRef _preparedSources;
    CFMutableDictionaryRef _inputs;
    NSMutableArray<LoomDisplayLayer *> *_pool28;
    NSMutableArray<LoomDisplayLayer *> *_pool4;
    NSMutableArray<LoomDisplayLayer *> *_poolRes;
    NSMutableArray<LoomDisplayLayer *> *_plainPool;
    NSMutableArray<LoomDisplayShapeLayer *> *_shapePool;
    NSHashTable<LoomArcLayer *> *_arcs;
    NSMutableDictionary<NSData *, CAKeyframeAnimation *> *_loops;
    NSMutableArray<LoomDisplayGradientLayer *> *_gradientPool;
    NSUInteger _clean28, _clean4, _cleanRes, _cleanPlain, _cleanShape, _cleanGrad;
    NSString *_fallbackReason;
    NSMutableSet<NSString *> *_missingPictures;
    NSMapTable<NSNumber *,CALayer *> *_pinned;
    NSHashTable<LoomPinGroup *> *_pinScrolls;
    NSArray<CALayer *> *_found;
}

static inline uint32_t poolBucketForKind(uint32_t kind) {
    if (kind == 28) return 1;
    if (kind == 4) return 2;
    if ((kind >= 9 && kind <= 13) || kind == 29 || kind == 40) return 3;
    return 0;
}

static inline const void *idKey(uint64_t identifier) {
    return (const void *)(uintptr_t)identifier;
}

static inline id getObj(CFMutableDictionaryRef dict, uint64_t identifier) {
    return dict ? (__bridge id)CFDictionaryGetValue(dict, idKey(identifier)) : nil;
}

static NSString *const glassInput = @"loom.glassInput";

static inline BOOL holdsGlassContent(const LayerStyle *s) {
    return (s->kind == LoomMacResourceGlass || s->kind == LoomMacResourceGlassGroup) && (s->flags & 1);
}

static inline CGRect inputBounds(const LayerStyle *s) {
    return CGRectMake(s->frame[0] + s->inner[0], s->frame[1] + s->inner[1], s->frame[2], s->frame[3]);
}

static inline CALayer *getLayer(CFMutableDictionaryRef dict, uint64_t identifier) {
    return dict ? (__bridge CALayer *)CFDictionaryGetValue(dict, idKey(identifier)) : nil;
}

static inline void setObj(CFMutableDictionaryRef dict, uint64_t identifier, id obj) {
    CFDictionarySetValue(dict, idKey(identifier), (__bridge const void *)obj);
}

static inline void removeObj(CFMutableDictionaryRef dict, uint64_t identifier) {
    if (dict) CFDictionaryRemoveValue(dict, idKey(identifier));
}

static LoomDisplayShapeLayer *dequeueShape(LoomMacDisplay *display) {
    if (display->_shapePool.count) {
        LoomDisplayShapeLayer *s = display->_shapePool.lastObject;
        [display->_shapePool removeLastObject];
        if (display->_shapePool.count < display->_cleanShape) display->_cleanShape = display->_shapePool.count;
        if (s.superlayer) [s removeFromSuperlayer];
        return s;
    }
    return [[LoomDisplayShapeLayer alloc] init];
}

static LoomDisplayLayer *dequeuePlain(LoomMacDisplay *display, uint32_t kind) {
    uint32_t bucket = poolBucketForKind(kind);
    NSMutableArray<LoomDisplayLayer *> *same = bucket == 1 ? display->_pool28 : bucket == 2 ? display->_pool4 : bucket == 3 ? display->_poolRes : nil;
    if (same.count) {
        LoomDisplayLayer *dl = same.lastObject;
        [same removeLastObject];
        if (bucket == 1 && same.count < display->_clean28) display->_clean28 = same.count;
        else if (bucket == 2 && same.count < display->_clean4) display->_clean4 = same.count;
        else if (bucket == 3 && same.count < display->_cleanRes) display->_cleanRes = same.count;
        return dl;
    }
    if (display->_plainPool.count) {
        LoomDisplayLayer *dl = display->_plainPool.lastObject;
        [display->_plainPool removeLastObject];
        if (display->_plainPool.count < display->_cleanPlain) display->_cleanPlain = display->_plainPool.count;
        dl->_poolKind = bucket;
        return dl;
    }
    LoomDisplayLayer *dl = [[LoomDisplayLayer alloc] init];
    dl->_poolKind = bucket;
    return dl;
}

static CAKeyframeAnimation *loopOf(LoomMacDisplay *display, NSString *path, const double (*rows)[7], size_t count, size_t length) {
    double look[7];
    memcpy(look, rows[0], sizeof(look));
    look[3] = 0;
    NSMutableData *key = [NSMutableData dataWithBytes:look length:sizeof(look)];
    [key appendBytes:rows[1] length:length * sizeof(look)];
    CAKeyframeAnimation *play = display->_loops[key];
    if (play) return play;
    NSMutableArray *values = [NSMutableArray arrayWithCapacity:count];
    NSMutableArray *times = [NSMutableArray arrayWithCapacity:count];
    NSMutableArray *curves = [NSMutableArray arrayWithCapacity:count];
    BOOL point = look[1] == 11;
    BOOL color = look[1] == 17 || look[1] == 26, size = look[1] == 19 || look[1] == 24;
    BOOL shape = look[1] == 14 || look[1] == 15;
    BOOL clip = look[1] == 20 || look[1] == 21;
    BOOL linear = YES;
    size_t at = 1;
    for (size_t i = 0; i < count; ++i) {
        const double *row = rows[at];
        [times addObject:@(row[1])];
        size_t extra = shape || clip || look[1] == 22 || look[1] == 9 || look[1] == 10 ? (size_t)row[2] : 0;
        if (shape) {
            CGPathRef frame = displayPath(&(LayerStyle){0}, (const uint8_t *)rows[at + 1], extra * sizeof(*rows), NULL);
            [values addObject:CFBridgingRelease(frame)];
        } else if (look[1] == 22) {
            const double *a = rows[at + 1] + 1, *b = rows[at + 2] + 1, *c = rows[at + 3] + 1;
            [values addObject:[NSValue valueWithCATransform3D:(CATransform3D){
                a[0],a[1],a[2],a[3],a[4],a[5],b[0],b[1],b[2],b[3],b[4],b[5],c[0],c[1],c[2],c[3]
            }]];
        } else if (clip) {
            const double *v = rows[at + 1];
            [values addObject:look[1] == 20 ? [NSValue valueWithRect:NSMakeRect(v[1], v[2], v[3], v[4])] : [NSValue valueWithPoint:NSMakePoint(v[1], v[2])]];
        } else if (extra) {
            NSMutableArray *stops = [NSMutableArray arrayWithCapacity:extra];
            for (size_t j = 1; j <= extra; ++j) {
                const double *stop = rows[at + j];
                [stops addObject:look[1] == 9 ? (__bridge id)srgb(stop + 1) : @(stop[0])];
            }
            [values addObject:stops];
        } else if (color) {
            [values addObject:(__bridge id)srgb(row + 2)];
        } else if (size) {
            [values addObject:[NSValue valueWithSize:NSMakeSize(row[2], row[3])]];
        } else if (point) {
            [values addObject:[NSValue valueWithPoint:NSMakePoint(row[2], row[3])]];
        } else {
            [values addObject:@(row[2])];
        }
        at += 1 + extra;
        if (!point && !color && !size && i + 1 < count) {
            linear &= row[3] == row[4] && row[5] == row[6];
            [curves addObject:[CAMediaTimingFunction functionWithControlPoints:row[3] :row[4] :row[5] :row[6]]];
        }
    }
    play = [CAKeyframeAnimation animationWithKeyPath:path];
    play.values = values;
    play.keyTimes = times;
    if (look[1] == 15) play.calculationMode = kCAAnimationDiscrete;
    else if (!linear) play.timingFunctions = curves;
    play.duration = look[4];
    play.autoreverses = look[5] != 0;
    play.repeatCount = look[6];
    play.fillMode = kCAFillModeBackwards;
    play.removedOnCompletion = NO;
    if (!display->_loops || display->_loops.count >= 32) display->_loops = [NSMutableDictionary new];
    display->_loops[key] = play;
    return play;
}

static void playTimedLoops(LoomMacDisplay *display, CALayer *layer, NSData *__strong *known, const uint8_t *bytes, size_t length, double delay, const double *clock) {
    const double (*rows)[7] = (const double (*)[7])bytes;
    size_t total = length / sizeof(*rows);
    while (total && rows[0][0] != 7) { rows++; total--; }
    if (!total && !*known) return;
    if (total && [*known isEqualToData:[NSData dataWithBytesNoCopy:(void *)rows length:total * sizeof(*rows) freeWhenDone:NO]]) return;
    static NSString *const paths[] = {@"opacity",@"transform.scale",@"transform.scale.x",@"transform.scale.y",@"transform.rotation.z",
                                      @"transform.translation.x",@"transform.translation.y",@"strokeStart",@"strokeEnd",
                                      @"colors",@"locations",@"endPoint",@"lineWidth",@"lineDashPhase",@"path",@"path",@"shadowOpacity",@"backgroundColor",@"cornerRadius",@"bounds.size",@"bounds",@"position",@"transform",@"shadowRadius",@"shadowOffset",@"borderWidth",@"borderColor"};
    static NSString *const tracks[] = {@"loom.kf.gradientColors", @"loom.kf.gradientStops", @"loom.kf.startAngle",
                                       @"loom.kf.lineWidth", @"loom.kf.lineDashPhase", @"loom.kf.path", @"loom.kf.path", @"loom.kf.shadowOpacity",
                                       @"loom.fill.color", @"loom.fill.radius", @"loom.fill.size", @"loom.clip.bounds", @"loom.clip.position", @"loom.kf.matrix", @"loom.shadow.radius", @"loom.shadow.offset", @"loom.border.width", @"loom.border.color"};
    if (*known && display.loopChanged) display.loopChanged(layer, NO);
    if (*known) for (size_t i = 0; i < sizeof(paths) / sizeof(*paths); ++i) [layer removeAnimationForKey:i < 9 ? paths[i] : tracks[i - 9]];
    *known = total ? [NSData dataWithBytes:rows length:total * sizeof(*rows)] : nil;
    for (size_t at = 0; at < total; ++at) {
        const double *head = rows[at];
        NSUInteger path = (NSUInteger)head[1];
        size_t count = (size_t)head[2];
        if (head[0] != 7 || path >= sizeof(paths) / sizeof(*paths) || count < 2 || count >= total - at) return;
        size_t used = count;
        BOOL gradient = path == 9 || path == 10;
        if (gradient || path == 14 || path == 15 || (path >= 20 && path <= 22)) {
            if (gradient && ![layer isKindOfClass:CAGradientLayer.class]) return;
            size_t cursor = at + 1;
            for (size_t i = 0; i < count; ++i) {
                if (cursor >= total || rows[cursor][0] != 8) return;
                double width = rows[cursor][2];
                if (!(width >= 1 && width <= total - cursor - 1)) return;
                if (path == 22 && width != 3) return;
                if (gradient && width != ((CAGradientLayer *)layer).colors.count) return;
                cursor += 1 + (size_t)width;
            }
            used = cursor - at - 1;
        }
        CAKeyframeAnimation *play = loopOf(display, paths[path], rows + at, count, used);
        NSString *key = path < 9 ? paths[path] : tracks[path - 9];
        if (delay > 0) {
            play = [play copy];
            play.beginTime = delay;
            CAAnimationGroup *group = [CAAnimationGroup animation];
            group.animations = @[play];
            group.duration = delay + play.duration * play.repeatCount * (play.autoreverses ? 2 : 1);
            [layer addAnimation:group forKey:key];
        } else {
            CALayer *timeline = layer.superlayer ? layer : display->_root;
            if (clock && clock[0] != 0) play.beginTime = clock[1] == 0 ? 0 : [timeline convertTime:clock[1] fromLayer:nil];
            else play.beginTime = [timeline convertTime:CACurrentMediaTime() + (head[3] - NSDate.date.timeIntervalSince1970) fromLayer:nil];
            [layer addAnimation:play forKey:key];
        }
        at += used;
    }
    if (total && display.loopChanged) display.loopChanged(layer, YES);
}

static void playLoops(LoomMacDisplay *display, CALayer *layer, NSData *__strong *known, const uint8_t *bytes, size_t length) {
    playTimedLoops(display, layer, known, bytes, length, 0, NULL);
}

static inline void detachInline(LoomMacDisplay *display, LoomDisplayLayer *dl) {
    if (!dl->_inlineMedia) return;
    if (display.detachInline) display.detachInline(dl->_inlineMedia);
    dl->_inlineMedia = nil;
}

static void roundedMask(LoomMacDisplay *display, CALayer *layer, CGRect bounds, CGFloat radius) {
    CAShapeLayer *mask = (CAShapeLayer *)layer.mask ?: dequeueShape(display);
    mask.frame = bounds;
    CGPathRef path = CGPathCreateWithRoundedRect((CGRect){CGPointZero,bounds.size},radius,radius,NULL);
    mask.path = path;
    CGPathRelease(path);
    layer.mask = mask;
}

static double cubicComponent(double u, double a, double b) {
    double v = 1 - u;
    return u * (3 * v * v * a + u * (3 * v * b + u));
}

static double playedFraction(CAAnimation *animation, double now) {
    if (!animation || animation.duration <= 0) return 1;
    double phase = ((now - animation.beginTime) * animation.speed + animation.timeOffset) / animation.duration;
    if (phase <= 0 || phase >= 1) return phase <= 0 ? 0 : 1;
    CAMediaTimingFunction *curve = animation.timingFunction;
    if (!curve) return phase;
    float a[2], b[2];
    [curve getControlPointAtIndex:1 values:a];
    [curve getControlPointAtIndex:2 values:b];
    double low = 0, high = 1;
    for (int i = 0; i < 18; i++) {
        double u = (low + high) / 2;
        if (cubicComponent(u, a[0], b[0]) < phase) low = u;
        else high = u;
    }
    return cubicComponent((low + high) / 2, a[1], b[1]);
}

static void changePicture(CALayer *layer, id image, double duration) {
    double now = [layer convertTime:CACurrentMediaTime() fromLayer:nil];
    CABasicAnimation *fade = [CABasicAnimation animationWithKeyPath:@"contents"];
    fade.duration = duration;
    fade.beginTime = now;
    fade.fromValue = layer.contents;
    fade.toValue = image;
    CABasicAnimation *prior = (CABasicAnimation *)[layer animationForKey:@"contents"];
    if ([prior isKindOfClass:CABasicAnimation.class] && prior.toValue == fade.fromValue) {
        double played = playedFraction(prior, now);
        if (prior.fromValue == image) {
            fade.timeOffset = (1 - played) * duration;
            fade.speed = MAX(played, 0.0001);
        } else if (played < 1) {
            CALayer *held = CALayer.layer;
            held.frame = layer.bounds;
            held.contents = layer.contents;
            held.contentsScale = layer.contentsScale;
            held.contentsCenter = layer.contentsCenter;
            held.contentsGravity = layer.contentsGravity;
            held.cornerRadius = layer.cornerRadius;
            held.masksToBounds = layer.masksToBounds;
            held.compositingFilter = @"plusL";
            CABasicAnimation *blend = [prior copy];
            blend.speed = 0;
            blend.timeOffset = played * blend.duration;
            [held addAnimation:blend forKey:@"contents"];
            [layer removeAnimationForKey:@"contents"];
            [layer insertSublayer:held atIndex:0];
            [CATransaction begin];
            [CATransaction setCompletionBlock:^{ [held removeFromSuperlayer]; }];
            CABasicAnimation *out = [CABasicAnimation animationWithKeyPath:@"opacity"];
            out.duration = duration;
            out.beginTime = now;
            out.fromValue = @1;
            out.toValue = @0;
            held.opacity = 0;
            [held addAnimation:out forKey:@"retire"];
            fade.fromValue = CFBridgingRelease(bgraImage([NSMutableData dataWithLength:4], 1, 1));
            [layer addAnimation:fade forKey:@"contents"];
            [CATransaction commit];
            return;
        }
    }
    [layer addAnimation:fade forKey:@"contents"];
}

static void changeDigit(CALayer *layer, const LayerStyle *s) {
    if (!layer.superlayer || !layer.contents) return;
    double now = [layer convertTime:CACurrentMediaTime() fromLayer:nil];
    CAAnimationGroup *previous = (CAAnimationGroup *)[layer animationForKey:@"enter"];
    CATransform3D leaving = CATransform3DIdentity;
    double opacity = 1;
    if ([previous isKindOfClass:CAAnimationGroup.class] && previous.animations.count == 2) {
        double left = 1 - playedFraction(previous, now);
        CABasicAnimation *move = (CABasicAnimation *)previous.animations[0];
        CABasicAnimation *fade = (CABasicAnimation *)previous.animations[1];
        CATransform3D start = [move.fromValue CATransform3DValue];
        leaving.m11 = leaving.m22 = 1 + left * (start.m11 - 1);
        leaving.m41 = left * start.m41;
        leaving.m42 = left * start.m42;
        opacity += left * ([fade.fromValue doubleValue] - 1);
    }
    CALayer *old = CALayer.layer;
    old.anchorPoint = layer.anchorPoint;
    old.bounds = layer.bounds;
    old.position = layer.position;
    old.contentsScale = layer.contentsScale;
    old.contentsGravity = layer.contentsGravity;
    old.contents = layer.contents;
    [layer.superlayer insertSublayer:old below:layer];
    [CATransaction begin];
    [CATransaction setCompletionBlock:^{ [old removeFromSuperlayer]; }];
    for (int i=0;i<2;i++) {
        CGFloat scale = s->args[2], offset = (i ? 1 : -1) * s->args[1] * layer.bounds.size.height;
        CATransform3D pose = CATransform3DMakeScale(scale,scale,1);
        pose.m41 = layer.bounds.size.width * (1-scale) * 0.5;
        pose.m42 = layer.bounds.size.height * (1-scale) * 0.5 + offset;
        CABasicAnimation *move = [CABasicAnimation animationWithKeyPath:@"transform"];
        CABasicAnimation *fade = [CABasicAnimation animationWithKeyPath:@"opacity"];
        move.fromValue = [NSValue valueWithCATransform3D:i ? pose : leaving];
        move.toValue = [NSValue valueWithCATransform3D:i ? CATransform3DIdentity : pose];
        fade.fromValue = i ? @(s->args[3]) : @(opacity);
        fade.toValue = i ? @1 : @(s->args[3]);
        CAAnimationGroup *roll = CAAnimationGroup.animation;
        move.duration = fade.duration = roll.duration = s->args[0];
        roll.timingFunction = [CAMediaTimingFunction functionWithControlPoints:s->color[0] :s->color[1] :s->color[2] :s->color[3]];
        roll.beginTime = now;
        roll.animations = @[move,fade];
        [(i ? layer : old) addAnimation:roll forKey:i ? @"enter" : @"retire"];
    }
    old.opacity = 0;
    [CATransaction commit];
}

static void unbindPin(LoomMacDisplay *display, LoomPinnedLayer *pin) {
    if (pin.pinKey && [display->_pinned objectForKey:pin.pinKey] == pin)
        [display->_pinned removeObjectForKey:pin.pinKey];
}

static void recycleRemovedLayer(LoomMacDisplay *display, CALayer *layer) {
    if (!layer) return;
    if ([layer isKindOfClass:LoomDisplayLayer.class]) {
        LoomDisplayLayer *dl = (LoomDisplayLayer *)layer;
        if ((dl->_dirty & LoomDirtyCapture) && display.protectLayer) {
            dl.hidden = YES;
            [dl removeFromSuperlayer];
            ((LoomProtectedLayer *)dl).owner = nil;
            display.protectLayer(dl, NO);
        }
        if (dl->_dirty & LoomDirtySpinner) {
            if (display.loopChanged) display.loopChanged(dl, NO);
            [dl removeAnimationForKey:@"spin"];
            dl.contents = nil;
        }
        playLoops(display, dl.mask ?: dl, &dl->_loops, NULL, 0);
        detachInline(display, dl);
        dl->_changesText = NO;
        if (display.removalDuration > 0 && dl->_poolKind == 3 && dl.contents && dl.superlayer) {
            CALayer *root = display->_root;
            CGRect frame = [dl.superlayer convertRect:dl.frame toLayer:root];
            [root addSublayer:dl];
            dl.frame = frame;
            CABasicAnimation *fade = [CABasicAnimation animationWithKeyPath:@"opacity"];
            fade.fromValue = @(dl.opacity);
            fade.toValue = @0;
            fade.duration = display.removalDuration;
            [CATransaction begin];
            [CATransaction setCompletionBlock:^{
                [dl removeFromSuperlayer];
                releasePaint(dl);
            }];
            dl.opacity = 0;
            [dl addAnimation:fade forKey:@"retire"];
            [CATransaction commit];
            return;
        }
        releasePaint(dl);
    } else if ([layer isKindOfClass:LoomDisplayShapeLayer.class]) playLoops(display,layer,&((LoomDisplayShapeLayer *)layer)->_loops,NULL,0);
    else if ([layer isKindOfClass:LoomDisplayGradientLayer.class]) playLoops(display,layer,&((LoomDisplayGradientLayer *)layer)->_loops,NULL,0);
    if (layer.animationKeys.count || layer.mask.name) { [layer removeFromSuperlayer]; retireObject(layer); return; }
    if ([layer isKindOfClass:LoomDisplayLayer.class]) {
        LoomDisplayLayer *dl = (LoomDisplayLayer *)layer;
        uint32_t d = dl->_dirty;
        if (!(d & LoomDirtyUnpoolable)) {
            uint32_t bucket = dl->_poolKind;
            if (bucket == 1 && !(d & (LoomDirtyContents | LoomDirtyMask | LoomDirtySublayers | LoomDirtyBorder | LoomDirtyClip | LoomDirtyShadow | LoomDirtyTransform)) && display->_pool28.count < 256) {
                [display->_pool28 addObject:dl];
                return;
            }
            if (bucket == 2 && !(d & (LoomDirtyContents | LoomDirtyMask | LoomDirtyShadow | LoomDirtyTransform)) && display->_pool4.count < 256) {
                if (d & LoomDirtySublayers) { dl.sublayers = nil; dl->_dirty &= ~LoomDirtySublayers; }
                [display->_pool4 addObject:dl];
                return;
            }
            if (bucket == 3 && !(d & (LoomDirtyMask | LoomDirtyBg | LoomDirtyBorder | LoomDirtyOpacity | LoomDirtyShadow | LoomDirtyTransform)) && display->_poolRes.count < 512) {
                if (d & LoomDirtySublayers) { dl.sublayers = nil; dl->_dirty &= ~LoomDirtySublayers; }
                [display->_poolRes addObject:dl];
                return;
            }
            if (display->_plainPool.count < 256) {
                resetDisplayLayer(dl);
                [display->_plainPool addObject:dl];
                return;
            }
        }
        [dl removeFromSuperlayer];
        if (d & LoomDirtySublayers) dl.sublayers = nil;
        if (d & LoomDirtyMask) { retireObject(dl.mask); dl.mask = nil; }
        if (d & LoomDirtyContents) dl.contents = nil;
        retireObject(dl);
        return;
    }
    if ([layer isKindOfClass:LoomDisplayShapeLayer.class] && display->_shapePool.count < 64) {
        LoomDisplayShapeLayer *sl = (LoomDisplayShapeLayer *)layer;
        sl.path = NULL;
        sl.fillColor = CGColorGetConstantColor(kCGColorBlack);
        sl.strokeColor = NULL;
        sl.lineWidth = 1;
        if (sl->_usedPath) {
            sl.strokeStart = 0;
            sl.strokeEnd = 1;
            sl.lineDashPattern = nil;
            sl.lineDashPhase = 0;
            sl.fillRule = kCAFillRuleNonZero;
            sl.lineCap = kCALineCapButt;
            sl.lineJoin = kCALineJoinMiter;
            sl->_usedPath = NO;
        }
        [display->_shapePool addObject:sl];
        return;
    }
    if ([layer isKindOfClass:LoomDisplayGradientLayer.class] && display->_gradientPool.count < 64) {
        LoomDisplayGradientLayer *gl = (LoomDisplayGradientLayer *)layer;
        if (gl->_mHasMask) { retireObject(gl.mask); gl.mask = nil; gl->_mHasMask = NO; }
        if (gl->_mBoundSpace) {
            if (display.gradientSpace) display.gradientSpace(gl, nil, 0, nil);
            gl->_mBoundSpace = NO;
        }
        if (!gl->_mTwoStop) {
            gl.colors = nil;
            gl.locations = nil;
            gl->_mUnitLocs = NO;
        }
        [display->_gradientPool addObject:gl];
        return;
    }
    [layer removeFromSuperlayer];
    layer.sublayers = nil;
    if (layer.mask) { retireObject(layer.mask); layer.mask = nil; }
    retireObject(layer);
}

static void finishPooledLayers(LoomMacDisplay *display) {
    NSUInteger n = display->_pool28.count;
    for (NSUInteger i = display->_clean28; i < n; i++) {
        CALayer *l = [display->_pool28 objectAtIndex:i];
        if (l.superlayer) [l removeFromSuperlayer];
    }
    display->_clean28 = n;
    n = display->_pool4.count;
    for (NSUInteger i = display->_clean4; i < n; i++) {
        CALayer *l = [display->_pool4 objectAtIndex:i];
        if (l.superlayer) [l removeFromSuperlayer];
    }
    display->_clean4 = n;
    n = display->_poolRes.count;
    for (NSUInteger i = display->_cleanRes; i < n; i++) {
        LoomDisplayLayer *dl = [display->_poolRes objectAtIndex:i];
        if (dl.superlayer) [dl removeFromSuperlayer];
        if (dl->_dirty & LoomDirtyContents) dl.contents = nil;
    }
    display->_cleanRes = n;
    n = display->_plainPool.count;
    for (NSUInteger i = display->_cleanPlain; i < n; i++) {
        CALayer *l = [display->_plainPool objectAtIndex:i];
        if (l.superlayer) [l removeFromSuperlayer];
    }
    display->_cleanPlain = n;
    n = display->_shapePool.count;
    for (NSUInteger i = display->_cleanShape; i < n; i++) {
        CALayer *l = [display->_shapePool objectAtIndex:i];
        if (l.superlayer) [l removeFromSuperlayer];
    }
    display->_cleanShape = n;
    n = display->_gradientPool.count;
    for (NSUInteger i = display->_cleanGrad; i < n; i++) {
        CALayer *l = [display->_gradientPool objectAtIndex:i];
        if (l.superlayer) [l removeFromSuperlayer];
    }
    display->_cleanGrad = n;
}

+ (void)performFrame:(void (NS_NOESCAPE ^)(void))updates {
    if (!NSThread.isMainThread) { updates(); return; }
    frameDepth++;
    @try { updates(); }
    @finally {
        frameDepth--;
        if (!frameDepth && beganFrame) {
            [CATransaction commit];
            beganFrame = NO;
        }
    }
}

- (instancetype)initWithRoot:(CALayer *)root {
    return [self initWithRoot:root enabled:[NSProcessInfo.processInfo.environment[@"TG_RUST_UI"] isEqual:@"1"]];
}

- (instancetype)initWithRoot:(CALayer *)root enabled:(BOOL)enabled {
    if ((self = [super init])) {
        _enabled = enabled;
        _root = root;
        _lowerRoot = CALayer.layer;
        _lowerRoot.anchorPoint = CGPointZero;
        _upperRoot = CALayer.layer;
        _upperRoot.anchorPoint = CGPointZero;
        _layers = CFDictionaryCreateMutable(NULL, 128, NULL, &kCFTypeDictionaryValueCallBacks);
        _prepared = CFDictionaryCreateMutable(NULL, 64, NULL, &kCFTypeDictionaryValueCallBacks);
        _pool28 = [NSMutableArray arrayWithCapacity:32];
        _pool4 = [NSMutableArray arrayWithCapacity:32];
        _poolRes = [NSMutableArray arrayWithCapacity:64];
        _plainPool = [NSMutableArray arrayWithCapacity:32];
        _shapePool = [NSMutableArray arrayWithCapacity:16];
        _gradientPool = [NSMutableArray arrayWithCapacity:16];
        _missingPictures = [NSMutableSet new];
    }
    return self;
}

- (void)dealloc {
    if (_handle) loom_bridge_free(_handle);
    if (_handle && NSThread.isMainThread) {
        @autoreleasepool {
            for (CALayer *layer in [(__bridge NSDictionary *)_layers objectEnumerator]) {
                if (![layer isKindOfClass:LoomDisplayLayer.class]) continue;
                LoomDisplayLayer *dl = (LoomDisplayLayer *)layer;
                releasePaint(dl);
                if (dl->_dirty & LoomDirtySublayers) dl.sublayers = nil;
            }
            for (CALayer *root in @[_root, _lowerRoot, _upperRoot]) {
                CALayer *content = [root valueForKey:@"loomContent"];
                if (!content) continue;
                content.sublayers = nil;
                [content removeFromSuperlayer];
                [root setValue:nil forKey:@"loomContent"];
            }
        }
    }
    if (_layers) CFRelease(_layers);
    if (_prepared) CFRelease(_prepared);
    if (_preparedSources) CFRelease(_preparedSources);
    if (_inputs) CFRelease(_inputs);
}

- (void)reviveArcs {
    for (LoomArcLayer *shape in _arcs) {
        if (!shape.superlayer) continue;
        double now = [shape convertTime:CACurrentMediaTime() fromLayer:nil];
        if (shape.turn && ![shape animationForKey:@"progressRotation"]) {
            shape.turn.beginTime = now;
            [shape addAnimation:shape.turn forKey:@"progressRotation"];
        }
        if (shape.sweep && ![shape animationForKey:@"progressIndefinite"]) {
            shape.sweep.beginTime = now;
            [shape addAnimation:shape.sweep forKey:@"progressIndefinite"];
        }
    }
}

- (NSString *)fallbackReason { return _fallbackReason; }
- (CALayer *)lowerRoot { return _lowerRoot; }
- (CALayer *)upperRoot { return _upperRoot; }
- (CALayer *)liftRoot { return _liftRoot; }
- (void)setRaisesInScrolls:(BOOL)enabled {
    if (_raisesInScrolls == enabled || !loom_ca_open_direct || !loom_ca_raise_in_scrolls) return;
    if (!_handle) _handle = loom_ca_open_direct().id;
    if (loom_ca_raise_in_scrolls(_handle,enabled)) _raisesInScrolls = enabled;
}

- (BOOL)hasUpperContent { return [[[_upperRoot valueForKey:@"loomContent"] sublayers] count] != 0; }

- (CALayer *)rootOfRoute:(NSUInteger)index isForeground:(BOOL)isForeground {
    uint64_t ident = UINT64_MAX-2-2*(uint64_t)index-(isForeground ? 1 : 0);
    CALayer *layer = getLayer(_layers, ident);
    if (!layer) {
        layer = CALayer.layer;
        layer.anchorPoint = CGPointZero;
        layer.actions = _root.actions;
        setObj(_layers, ident, layer);
    }
    return layer;
}

- (void)scrollPins:(CGFloat)offset {
    for (LoomPinGroup *group in _pinScrolls) [group slide:offset];
}

- (void)placePin:(CALayer *)layer at:(CGFloat)y fixed:(BOOL)fixed {
    if (![layer isKindOfClass:LoomPinnedLayer.class]) return;
    LoomPinnedLayer *pin = (LoomPinnedLayer *)layer;
    if (pin.fixed != fixed) {
        pin.fixed = fixed;
        pin.group.regroup = YES;
    }
    if (pin.transform.m42 != y) pin.transform = CATransform3DMakeTranslation(0, y, 0);
}

- (CALayer *)pinnedLayerOfNode:(uint32_t)node ordinal:(uint32_t)ordinal {
    return [_pinned objectForKey:@((uint64_t)node << 32 | ordinal)];
}

- (CALayer *)holdRow:(uint64_t)identity isHeld:(BOOL)isHeld {
    return _handle && loom_ca_hold ? getLayer(_layers, loom_ca_hold(_handle,identity,isHeld)) : nil;
}

- (CALayer *)lettersOnPage:(uint64_t)page node:(uint32_t)node ordinal:(uint32_t)ordinal {
    if (!_handle || !loom_ca_letters) return nil;
    return getLayer(_layers, loom_ca_letters(_handle,page,node,ordinal));
}

- (CALayer *)lastLayerOnPage:(uint64_t)page scroll:(uint32_t)scroll {
    if (!_handle || !loom_ca_last) return nil;
    return getLayer(_layers, loom_ca_last(_handle,page,scroll));
}

- (void)routePage:(uint64_t)page index:(NSUInteger)index node:(uint32_t)node ordinal:(uint32_t)ordinal {
    if (!loom_ca_open_direct || !loom_ca_route) return;
    if (!_handle) _handle = loom_ca_open_direct().id;
    loom_ca_route(_handle,page,(uint32_t)index,node,ordinal);
}

static NSArray<CALayer *> *wallpaperTiles(CALayer *layer, BOOL tiles) {
    NSIndexSet *found = [layer.sublayers indexesOfObjectsPassingTest:^BOOL(CALayer *part, NSUInteger i, BOOL *stop) {
        return [part.name isEqual:@"tile"] == tiles;
    }];
    return found.count ? [layer.sublayers objectsAtIndexes:found] : @[];
}

static bool missingPicture(LoomMacDisplay *display, uint64_t identifier, NSString *name, BOOL mask) {
    NSString *reason = [NSString stringWithFormat:@"Missing %@ %@", mask ? @"picture mask" : @"picture", name];
    if (display.requiresResolvedPictures) {
        display->_fallbackReason = reason;
        return false;
    }
    if (![display->_missingPictures containsObject:reason]) {
        [display->_missingPictures addObject:reason];
        NSLog(@"%@", reason);
    }
    setObj(display->_prepared, identifier, CALayer.layer);
    return true;
}

static CALayer *rootLayer(LoomMacDisplay *display, uint64_t identifier) {
    if (identifier < UINT64_MAX-130 && identifier) return nil;
    if (identifier == UINT64_MAX-130) {
        if (!display->_liftRoot) {
            display->_liftRoot = CALayer.layer;
            display->_liftRoot.anchorPoint = CGPointZero;
        }
        return display->_liftRoot;
    }
    if (!identifier) return display->_root;
    if (identifier == UINT64_MAX) return display->_lowerRoot;
    if (identifier == UINT64_MAX-1) return display->_upperRoot;
    uint64_t place = UINT64_MAX-2-identifier;
    return [display rootOfRoute:(NSUInteger)place/2 isForeground:place%2];
}

static CALayer *contentLayer(CALayer *root) {
    CALayer *content = [root valueForKey:@"loomContent"];
    if (!content) {
        content = CALayer.layer;
        content.anchorPoint = CGPointZero;
        content.actions = @{@"backgroundColor": NSNull.null, @"bounds": NSNull.null};
        [root setValue:content forKey:@"loomContent"];
        [root addSublayer:content];
    }
    return content;
}

- (CGColorRef)backgroundColor { return contentLayer(_root).backgroundColor; }
- (void)setBackgroundColor:(CGColorRef)color { contentLayer(_root).backgroundColor = color; }

static BOOL isHostedField(LoomMacDisplay *display, const LayerStyle *s) {
    return ((s->flags & 4) && display.providesSearchFields) || ((s->flags & 128) && display.providesTextFields);
}

enum { resizeBottom = 1 << 10, bottomContent = 1 << 12 };

static void resizeLayer(CALayer *layer, CGSize size, CFTimeInterval duration, CAMediaTimingFunction *timing, uint32_t flags, BOOL glass) {
    if (!(size.width > 0 && size.height > 0) || CGSizeEqualToSize(size, layer.bounds.size)) return;
    CGFloat height = size.height;
    CGRect start = layer.bounds;
    start.size = size;
    if (flags & bottomContent) start.origin.y += layer.bounds.size.height - height;
    CGPoint origin = layer.position;
    origin.x += (size.width - layer.bounds.size.width) * layer.anchorPoint.x;
    origin.y += (layer.bounds.size.height - height) * (1 - layer.anchorPoint.y);
    CABasicAnimation *bounds = [CABasicAnimation animationWithKeyPath:@"bounds"];
    bounds.fromValue = [NSValue valueWithRect:start];
    bounds.toValue = [NSValue valueWithRect:layer.bounds];
    CABasicAnimation *position = [CABasicAnimation animationWithKeyPath:@"position"];
    position.fromValue = [NSValue valueWithPoint:origin];
    position.toValue = [NSValue valueWithPoint:layer.position];
    bounds.duration = position.duration = duration;
    bounds.timingFunction = position.timingFunction = timing;
    if (!glass && (flags & resizeBottom)) {
        CAAnimationGroup *clip = [CAAnimationGroup animation];
        clip.duration = duration;
        clip.animations = @[bounds, position];
        [layer addAnimation:clip forKey:@"loom.resize.clip"];
    } else {
        [layer addAnimation:bounds forKey:glass ? @"loom.resize.bounds" : bounds.keyPath];
        [layer addAnimation:position forKey:position.keyPath];
    }
}

static void resizeFromBottom(CALayer *layer, CGSize size, LayerStyle style) {
    BOOL glass = style.kind == LoomMacResourceGlass;
    CAMediaTimingFunction *timing = [CAMediaTimingFunction functionWithControlPoints:style.color[0] :style.color[1] :style.color[2] :style.color[3]];
    resizeLayer(layer, size, glass ? style.radii[1] : style.args[5], timing, style.flags, glass);
}

void LoomMacMatchResize(CALayer *layer, CABasicAnimation *bounds) {
    resizeLayer(layer, [bounds.fromValue rectValue].size, bounds.duration, bounds.timingFunction, 0, NO);
}

static bool apply(uintptr_t context, uint32_t event, uint64_t identifier, uint64_t identity, uint32_t instance,
                  const LayerStyle *s, const uint8_t *bytes, size_t length, const uint64_t *children, size_t count) {
    LoomMacDisplay *display = (__bridge LoomMacDisplay *)(void *)context;
    CGRect frame = CGRectMake(s->frame[0] + s->shift[0],s->frame[1] + s->shift[1],s->frame[2],s->frame[3]);
    if (event == 23) {
        if (display->_panel || !loom_ca_scene_asset || s->args[0] < 1 || s->args[1] < 1 || s->args[0] > 2048 || s->args[1] > 2048 || !(s->args[2] > 0)) return false;
        CALayer *root = CALayer.layer;
        root.frame = CGRectMake(0,0,s->args[0]/s->args[2],s->args[1]/s->args[2]);
        LoomMacDisplay *panel = [[LoomMacDisplay alloc] initWithRoot:root enabled:display->_enabled];
        panel->_presentingPage = display->_presentingPage;
        panel.maskImage = display.maskImage;
        panel.resourceContent = display.resourceContent;
        panel.mediaOpacity = display.mediaOpacity;
        panel.resourceLayer = display.resourceLayer;
        panel.shaderSource = display.shaderSource;
        panel.blurLayer = display.blurLayer;
        panel.bindDeferredPaint = display.bindDeferredPaint;
        display->_panel = panel;
        return true;
    }
    if (event == 24 || event == 25) {
        LoomMacDisplay *panel = display->_panel;
        display->_panel = nil;
        if (!panel || event == 25) return true;
        size_t w = s->args[0], h = s->args[1];
        CGFloat scale = s->args[2];
        void (^changed)(void) = display.sceneChanged;
        dispatch_async(dispatch_get_main_queue(), ^{
            CGContextRef bitmap = CGBitmapContextCreate(NULL, w, h, 8, w * 4, srgbSpace(), kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
            if (!bitmap) return;
            CGContextTranslateCTM(bitmap,0,h);
            CGContextScaleCTM(bitmap,scale,-scale);
            [panel->_lowerRoot renderInContext:bitmap];
            [panel->_root renderInContext:bitmap];
            [panel->_upperRoot renderInContext:bitmap];
            bool loaded = loom_ca_scene_asset(identifier,w,h,CGBitmapContextGetData(bitmap),w*h*4);
            CGContextRelease(bitmap);
            if (loaded && changed) changed();
        });
        return true;
    }
    if (display->_panel) display = display->_panel;
    switch (event) {
        case 20: return display.sceneModel && loom_ca_scene_asset;
        case 21: {
            NSString *name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            if (!name || !display.sceneModel || !loom_ca_scene_asset) return false;
            void (^changed)(void) = display.sceneChanged;
            display.sceneModel(name, ^(NSData *payload) {
                if (!payload.length || payload.length > 128u << 20) return;
                dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                    if (loom_ca_scene_asset(identifier,0,0,payload.bytes,payload.length) && changed) dispatch_async(dispatch_get_main_queue(), changed);
                });
            });
            return true;
        }
        case 22: {
            NSString *name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            if (!name || !display.maskImage || !loom_ca_scene_asset) return false;
            void (^changed)(void) = display.sceneChanged;
            __block BOOL started = NO;
            display.maskImage(name, ^(CGImageRef image) {
                size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
                if (!w || !h || w > 2048 || h > 2048 || started) return;
                started = YES;
                CGImageRetain(image);
                dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                    CGContextRef bitmap = CGBitmapContextCreate(NULL, w, h, 8, w * 4, srgbSpace(), kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
                    if (bitmap) {
                        CGContextDrawImage(bitmap, CGRectMake(0,0,w,h), image);
                        if (loom_ca_scene_asset(identifier,w,h,CGBitmapContextGetData(bitmap),w*h*4) && changed) dispatch_async(dispatch_get_main_queue(), changed);
                        CGContextRelease(bitmap);
                    }
                    CGImageRelease(image);
                });
            });
            return started;
        }
        case 0: {
            if (s->kind == vectorBitmap) {
                CGImageRef image = rasterShape(s, bytes, length);
                if (!image) return false;
                setObj(display->_prepared, identifier, (__bridge id)image);
                CGImageRelease(image);
                return true;
            }
            if (s->kind == finAnimation) {
                CAKeyframeAnimation *cycle = finCycle(s, bytes, length);
                if (cycle) setObj(display->_prepared, identifier, cycle);
                return true;
            }
            if (s->kind == wallpaperPattern) {
                NSString *name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
                if (!name || !display.wallpaperImage) return false;
                setObj(display->_prepared, identifier, name);
                return true;
            }
            BOOL mask = s->kind == 18;
            uint32_t resource = s->kind == displacementGroup ? LoomMacResourceGlass : s->kind == shaderGroup ? LoomMacResourceShader : s->kind;
            if (!mask && resource != LoomMacResourceShader && resource != LoomMacResourceGlass && resource != LoomMacResourceGlassGroup && (resource < LoomMacResourceText || resource > LoomMacResourceControl)) return true;
            id prepared;
            if (resource == LoomMacResourceText && !(s->flags & (1 << 14)) && s->args[3] > 0) {
                prepared = smoothedLine([[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding], frame.size, s);
            } else if (s->kind == shaderGroup && (s->flags & 2) && display.blurLayer) {
                prepared = display.blurLayer(CGSizeMake(s->args[0], s->args[1]), CGSizeMake(s->args[2], s->args[3]),
                    CGRectMake(s->color[0], s->color[1], s->color[2], s->color[3]), (uint32_t)s->args[4], s->args[5]);
            } else {
                prepared = !mask && display.resourceContent ? display.resourceContent(resource,identity,instance,frame,resource == LoomMacResourceText ? ((s->flags >> 8) & 1) | ((s->flags >> 10) & 30) : 0) : nil;
            }
            CALayer *content = [prepared isKindOfClass:CALayer.class] ? prepared : nil;
            NSString *name = nil;
            if (!prepared) {
                name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
                content = !mask && display.resourceLayer ? display.resourceLayer(resource,identity,instance,name,frame) : nil;
                if (!content && (mask || s->kind == LoomMacResourcePicture) && display.decodedPicture) {
                    content = decodedLayer(display.decodedPicture(name),mask ? display->_presentingPage : 0,(uint32_t)s->args[0],s->args[1]);
                }
                if (!content && mask && display.maskImage && loom_ca_bitmap_info) {
                    __block CALayer *maskPrepared = nil;
                    uint64_t page = display->_presentingPage;
                    uint32_t element = (uint32_t)s->args[0];
                    CGFloat scale = s->args[1];
                    display.maskImage(name, ^(CGImageRef image) {
                        BitmapInfo b = loom_ca_bitmap_info(0,page,element,CGImageGetWidth(image),CGImageGetHeight(image));
                        if (b.width && b.height) maskPrepared = imageLayer(image,b,scale);
                    });
                    content = maskPrepared;
                }
                if (!content && mask) return missingPicture(display,identifier,name,YES);
                if (!content && s->kind == LoomMacResourcePicture) {
                    if (length) return missingPicture(display,identifier,name,NO);
                    content = CALayer.layer;
                }
                prepared = content;
            }
            if (content && s->kind == shaderGroup) {
                CALayer *source = display.shaderSource ? display.shaderSource(content) : nil;
                if (!source || source == content) {
                    if (!name) name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
                    display->_fallbackReason = [NSString stringWithFormat:@"Missing shader input for %@",name];
                    return false;
                }
                if (!display->_preparedSources) display->_preparedSources = CFDictionaryCreateMutable(NULL, 8, NULL, &kCFTypeDictionaryValueCallBacks);
                setObj(display->_preparedSources, identifier, source);
            }
            if (prepared) setObj(display->_prepared, identifier, prepared);
            if (!prepared && s->kind != LoomMacResourceText) {
                if (!name) name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
                display->_fallbackReason = [NSString stringWithFormat:@"Missing Mac resource %u for instance %u (%@)",s->kind,instance,name];
                return false;
            }
            return true;
        }
        case 1:
            if (!beganFrame) {
                [CATransaction begin];
                [CATransaction setDisableActions:YES];
                beganFrame = YES;
            }
            return true;
        case 3: {
            CALayer *root = rootLayer(display,identifier);
            CALayer *parent = root ? contentLayer(root) : getLayer(display->_layers, identifier);
            if ([parent isKindOfClass:LoomDisplayLayer.class]) {
                if (count > 0) ((LoomDisplayLayer *)parent)->_dirty |= LoomDirtySublayers;
                else if (!((LoomDisplayLayer *)parent)->_kept && !((LoomDisplayLayer *)parent)->_inlineMedia) ((LoomDisplayLayer *)parent)->_dirty &= ~LoomDirtySublayers;
            }
            if ([parent isKindOfClass:LoomPinGroup.class]) {
                NSMutableArray *order = [NSMutableArray arrayWithCapacity:count];
                for (size_t i = 0; i < count; ++i) [order addObject:getLayer(display->_layers, children[i])];
                [(LoomPinGroup *)parent order:order];
                return true;
            }
            if (s->kind == wallpaperPattern) {
                NSMutableArray *order = [NSMutableArray arrayWithCapacity:count];
                for (size_t i=0;i<count;i++) [order addObject:getLayer(display->_layers, children[i])];
                [order addObjectsFromArray:wallpaperTiles(parent,YES)];
                parent.sublayers = order;
                return true;
            }
            if (s->kind == shaderGroup || s->kind == displacementGroup || s->kind == LoomMacResourceGlassGroup) parent = getLayer(display->_inputs, identifier);
            if (s->kind == LoomMacResourceGlass && !(parent = getLayer(display->_inputs, identifier))) return true;
            if (count == 0) {
                if (s->kind == 19) {
                    if (parent.sublayers.count) parent.sublayers = nil;
                    if (parent.mask.sublayers.count) parent.mask.sublayers = nil;
                } else {
                    if (parent.sublayers.count) parent.sublayers = nil;
                }
                return true;
            }
            __unsafe_unretained id stackBuf[64];
            __unsafe_unretained id *buf = count <= 64 ? stackBuf : (__unsafe_unretained id *)malloc(count * sizeof(id));
            for (size_t i=0;i<count;i++) buf[i] = getLayer(display->_layers, children[i]);
            if (s->kind == 19) {
                NSUInteger split = (NSUInteger)s->args[0];
                parent.sublayers = [NSArray arrayWithObjects:buf count:split];
                parent.mask.sublayers = [NSArray arrayWithObjects:buf + split count:count - split];
            } else {
                NSArray<CALayer *> *cur = parent.sublayers;
                BOOL same = cur.count == count;
                if (same) {
                    for (size_t i = 0; i < count; i++) {
                        if ([cur objectAtIndex:i] != buf[i]) { same = NO; break; }
                    }
                }
                if (!same) parent.sublayers = [NSArray arrayWithObjects:buf count:count];
            }
            if (buf != stackBuf) free(buf);
            return true;
        }
        case 9: {
            CALayer *content = contentLayer(rootLayer(display,identifier));
            content.bounds = (CGRect){CGPointMake(s->inner[0],s->inner[1]),content.bounds.size};
            return true;
        }
        case 4: {
            if (identifier == UINT64_MAX-130) {
                [display->_liftRoot removeFromSuperlayer];
                display->_liftRoot = nil;
                return true;
            }
            CALayer *input = getLayer(display->_inputs, identifier);
            if ([input.name isEqualToString:glassInput]) [input removeFromSuperlayer];
            removeObj(display->_inputs, identifier);
            CALayer *removed = getLayer(display->_layers, identifier);
            removeObj(display->_layers, identifier);
            if (s->kind == captureGroup && [removed isKindOfClass:LoomDisplayLayer.class]) {
                ((LoomDisplayLayer *)removed)->_poolKind = 0;
                ((LoomDisplayLayer *)removed)->_dirty |= LoomDirtyUnpoolable;
            }
            if ([removed isKindOfClass:LoomPinnedLayer.class]) unbindPin(display, (LoomPinnedLayer *)removed);
            recycleRemovedLayer(display, removed);
            return true;
        }
        case 5:
            finishPooledLayers(display);
            if (!frameDepth) { [CATransaction commit]; beganFrame = NO; }
            if (CFDictionaryGetCount(display->_prepared)) {
                CFDictionaryApplyFunction(display->_prepared, recyclePaint, NULL);
                CFDictionaryRemoveAllValues(display->_prepared);
            }
            if (display->_preparedSources && CFDictionaryGetCount(display->_preparedSources)) CFDictionaryRemoveAllValues(display->_preparedSources);
            return true;
        case 12: {
            CALayer *layer = getLayer(display->_layers, identifier);
            CATransition *transition = [CATransition animation];
            transition.duration = s->radii[3];
            BOOL linear = s->kind == 5 && s->radii[1] != 0;
            transition.timingFunction = [CAMediaTimingFunction functionWithName:linear ? kCAMediaTimingFunctionLinear : kCAMediaTimingFunctionEaseOut];
            double edge = s->radii[2];
            transition.type = edge == 0 ? kCATransitionFade : edge == 3 ? kCATransitionMoveIn : kCATransitionPush;
            if (fabs(edge) == 2) transition.subtype = edge > 0 ? kCATransitionFromRight : kCATransitionFromLeft;
            else if (edge != 0) transition.subtype = edge > 0 ? kCATransitionFromTop : kCATransitionFromBottom;
            [layer addAnimation:transition forKey:kCATransition];
            if ([layer isKindOfClass:LoomDisplayLayer.class]) ((LoomDisplayLayer *)layer)->_dirty |= LoomDirtyUnpoolable;
            return true;
        }
        case 11:
            changeDigit(getLayer(display->_layers, identifier),s);
            return true;
        case 10: {
            NSMutableArray *found = [NSMutableArray arrayWithCapacity:count];
            for (size_t i=0;i<count;i++) {
                CALayer *layer = getLayer(display->_layers, children[i]);
                if (layer) [found addObject:layer];
            }
            display->_found = found;
            return true;
        }
        case 6:
            if (CFDictionaryGetCount(display->_prepared)) {
                CFDictionaryApplyFunction(display->_prepared, recyclePaint, NULL);
                CFDictionaryRemoveAllValues(display->_prepared);
            }
            if (display->_preparedSources && CFDictionaryGetCount(display->_preparedSources)) CFDictionaryRemoveAllValues(display->_preparedSources);
            return true;
        case 7:
            display->_fallbackReason = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            return true;
    }
    CALayer *layer = getLayer(display->_layers, identifier);
    if (s->kind == LoomMacResourceMedia && display.mediaOpacity) {
        id content = event == 8 ? layer.sublayers.firstObject : getObj(display->_prepared, identifier);
        if ([content isKindOfClass:CALayer.class]) display.mediaOpacity(content, s->args[0], (float)s->args[1], s->args[3]);
    }
    BOOL group = (s->kind >= 3 && s->kind <= 8) || s->kind == 14 || s->kind == 18 || s->kind == 19 || s->kind == 21 || s->kind == 23 || s->kind == 33 || s->kind == wallpaperPattern || s->kind == heldRow || s->kind == rowPinned || s->kind == pinScroll || s->kind == captureGroup || (s->kind >= 25 && s->kind <= 27);
    CGRect bounds = (CGRect){group ? CGPointMake(s->frame[0] + s->inner[0],s->frame[1] + s->inner[1]) : CGPointZero,frame.size};
    if (s->kind == 6) {
        frame.origin.x += bounds.size.width * s->color[0];
        frame.origin.y += bounds.size.height * s->color[1];
    }
    CGSize oldSize = CGSizeZero;
    if ((s->flags & resizeBottom) && (s->kind == 4 || s->kind == LoomMacResourceGlass) && !CGSizeEqualToSize(layer.bounds.size, bounds.size)) {
        CALayer *source = s->kind == 4 ? layer : layer.sublayers.firstObject;
        oldSize = (source.presentationLayer ?: layer).bounds.size;
    }
    if (event == 8) {
        if ([layer isKindOfClass:LoomDisplayLayer.class]) {
            LoomDisplayLayer *dl = (LoomDisplayLayer *)layer;
            if (!CGPointEqualToPoint(dl->_mPos, frame.origin)) { dl->_mPos = frame.origin; dl.position = frame.origin; }
            if (group && !CGRectEqualToRect(dl->_mBounds, bounds)) { dl->_mBounds = bounds; dl.bounds = bounds; }
            if (s->kind == LoomMacResourceMedia) dlSetOpacity(dl, (float)s->args[2]);
        } else {
            layer.position = frame.origin;
            if (group) layer.bounds = bounds;
        }
        if (s->kind == captureGroup) {
            [(LoomProtectedLayer *)layer verifyMask];
            layer.mask.frame = bounds;
        }
        if (holdsGlassContent(s)) getLayer(display->_inputs, identifier).bounds = inputBounds(s);
        return true;
    }
    LoomDisplayLayer *dl = nil;
    if (!layer) {
        if (s->kind == 1 || s->kind == 2 || s->kind == 20) {
            layer = dequeueShape(display);
        } else if (s->kind >= 15 && s->kind <= 17) {
            if (display->_gradientPool.count) {
                layer = display->_gradientPool.lastObject;
                [display->_gradientPool removeLastObject];
                if (display->_gradientPool.count < display->_cleanGrad) display->_cleanGrad = display->_gradientPool.count;
            } else {
                layer = [[LoomDisplayGradientLayer alloc] init];
            }
        } else if (s->kind == 8 && (s->flags & 256)) {
            layer = [NSClassFromString(@"CABackdropLayer") layer];
            if (layer) [layer setValue:@1 forKey:@"scale"];
            else layer = CALayer.layer;
            layer.anchorPoint = CGPointZero;
        } else if (s->kind == 25) {
            layer = CAReplicatorLayer.layer;
            layer.anchorPoint = CGPointZero;
        } else if (s->kind == captureGroup) {
            LoomProtectedLayer *protected = LoomProtectedLayer.layer;
            protected.hidden = YES;
            protected.owner = display;
            dl = protected;
            layer = dl;
        } else {
            dl = s->kind == pinScroll ? LoomPinGroup.layer : s->kind == rowPinned ? LoomPinnedLayer.layer : dequeuePlain(display, s->kind);
            layer = dl;
        }
        setObj(display->_layers, identifier, layer);
        [layer setValue:@(CACurrentMediaTime()) forKey:@"loomOwned"];
    } else if ([layer isKindOfClass:LoomDisplayLayer.class]) {
        dl = (LoomDisplayLayer *)layer;
    }
    if (dl) {
        if (s->kind == 30 && (s->flags & 24)) playLoops(display, dl, &dl->_loops, bytes, length);
        dlSetBoundsPos(dl, bounds, frame.origin);
        if (s->kind == LoomMacResourceMedia) dlSetOpacity(dl, (float)s->args[2]);
    } else {
        layer.bounds = bounds;
        layer.position = frame.origin;
    }
    switch (s->kind) {
        case rotatingArc:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            if (!display->_arcs) display->_arcs = NSHashTable.weakObjectsHashTable;
            updateArc(layer, s, display->_arcs);
            break;
        case vectorBitmap:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            layer.contentsScale = s->args[5];
            layer.edgeAntialiasingMask = (s->flags & 256) ? 0 : kCALayerLeftEdge | kCALayerRightEdge | kCALayerTopEdge | kCALayerBottomEdge;
            layer.contents = getObj(display->_prepared, identifier);
            break;
        case finAnimation: {
            dl->_dirty |= LoomDirtyUnpoolable | LoomDirtySpinner;
            CAKeyframeAnimation *cycle = getObj(display->_prepared, identifier);
            layer.contentsScale = s->args[5];
            layer.contents = cycle.values.firstObject;
            if (cycle) {
                CAAnimation *running = [layer animationForKey:@"spin"];
                CAKeyframeAnimation *play = [cycle copy];
                play.beginTime = running ? running.beginTime : [layer convertTime:CACurrentMediaTime() fromLayer:nil];
                [layer addAnimation:play forKey:@"spin"];
                if (!running && display.loopChanged) display.loopChanged(layer, YES);
            } else {
                if (display.loopChanged) display.loopChanged(layer, NO);
                [layer removeAnimationForKey:@"spin"];
            }
            break;
        }
        case captureGroup:
            dl->_dirty |= LoomDirtyUnpoolable | LoomDirtyCapture;
            [(LoomProtectedLayer *)layer verifyMask];
            if (!layer.mask) break;
            layer.mask.frame = bounds;
            if (s->flags & 1) {
                roundedMask(display,layer.mask,layer.mask.bounds,s->radii[0]);
            } else {
                layer.mask.mask = nil;
            }
            break;
        case heldRow:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            break;
        case pinScroll:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            if (!display->_pinScrolls) display->_pinScrolls = [NSHashTable weakObjectsHashTable];
            [display->_pinScrolls addObject:(LoomPinGroup *)layer];
            break;
        case rowPinned: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            if (!display->_pinned) display->_pinned = [NSMapTable strongToWeakObjectsMapTable];
            LoomPinnedLayer *pin = (LoomPinnedLayer *)layer;
            NSNumber *key = @((uint64_t)s->args[0] << 32 | (uint64_t)s->args[1]);
            if (![pin.pinKey isEqual:key]) {
                unbindPin(display, pin);
                pin.pinKey = key;
            }
            [display->_pinned setObject:pin forKey:key];
            break;
        }
        case 28: case 31: {
            if (dl) playLoops(display, dl, &dl->_loops, bytes, length);
            CAEdgeAntialiasingMask edges = s->flags & 2 ? 0 : kAllEdges;
            float opacity = (s->flags & 64) ? (float)s->args[s->kind == 31 ? 1 : 0] : 1.0f;
            if (dl) {
                dlSetEdges(dl, edges);
                dlSetOpacity(dl, opacity);
            } else {
                layer.edgeAntialiasingMask = edges;
                layer.opacity = opacity;
            }
            if (s->kind == 28 && (s->flags & 16)) {
                paintDrawnBox(layer, dl, bounds, s->radii, s->color, s->args[5]);
                break;
            }
            if (s->kind == 28) {
                if (dl) {
                    if (dl->_dirty & LoomDirtyContents) {
                        dlClearContents(dl);
                        dlSetClips(dl, NO);
                    }
                } else if (layer.contents) {
                    layer.contents = nil;
                    layer.contentsGravity = kCAGravityResize;
                    layer.contentsRect = CGRectMake(0, 0, 1, 1);
                    layer.masksToBounds = NO;
                }
            }
            if (s->kind == 31) {
                BOOL hosted = isHostedField(display, s);
                if (dl) dlSetBorderRgba(dl, hosted ? 0 : s->args[0], !hosted, s->color);
                else { layer.borderColor = hosted ? NULL : srgb(s->color); layer.borderWidth = hosted ? 0 : s->args[0]; }
            } else {
                BOOL hasBg = !isHostedField(display, s);
                if (dl) dlSetBgRgba(dl, hasBg, s->color);
                else layer.backgroundColor = hasBg ? srgb(s->color) : NULL;
            }
            double radius = 0;
            CACornerMask mask = kAllCorners;
            uniformCorners(s->radii, &radius, &mask);
            if (dl) dlSetCorners(dl, radius, mask, (s->flags & 1) != 0);
            else applyCorners(layer, radius, mask, (s->flags & 1) != 0);
            break;
        }
        case 1: case 2: {
            CAShapeLayer *ink = (CAShapeLayer *)layer;
            CGPathRef path = shape(bounds,s->radii,s->kind == 2 ? s->args[0]/2 : 0);
            ink.path = path; CGPathRelease(path);
            ink.fillColor = s->kind == 1 ? srgb(s->color) : NULL;
            ink.strokeColor = s->kind == 2 && !isHostedField(display, s) ? srgb(s->color) : NULL;
            ink.lineWidth = s->args[0];
            break;
        }
        case 30:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            layer.backgroundColor = srgb(s->color);
            layer.shadowOffset = CGSizeMake(s->args[0],s->args[1]);
            layer.shadowRadius = s->args[2];
            layer.borderWidth = (s->flags & 24) ? 0 : s->args[4];
            if (layer.borderWidth > 0) {
                layer.borderColor = srgb(s->radii);
                layer.cornerRadius = bounds.size.width / 2;
                layer.shadowColor = srgb((double[]){0, 0, 0, s->args[3]});
                layer.shadowOpacity = 1;
            } else {
                layer.borderColor = NULL;
                layer.cornerRadius = s->radii[0];
                layer.shadowColor = NSColor.blackColor.CGColor;
                layer.shadowOpacity = s->args[3];
            }
            if (s->flags & 16) {
                float shown = s->flags & 32 ? (float)s->args[4] : 1.0f;
                if (dl) dlSetOpacity(dl, shown);
                else layer.opacity = shown;
            }
            break;
        case 53:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            if (display.thumbLens) display.thumbLens(layer, CGRectMake(s->args[0], s->args[1], s->args[2], s->args[3]), s->args[4], s->args[5]);
            break;
        case 35:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            paintSliderKnob(layer, bounds, s);
            break;
        case 3: case 7:
            if (dl) dl->_dirty |= LoomDirtyShadow;
            castShadow(layer, bounds, s, s->args, s->kind == 3);
            if (dl) playTimedLoops(display, dl, &dl->_loops, bytes, length, s->args[3], NULL);
            break;
        case 4: {
            if (oldSize.height) resizeFromBottom(layer, oldSize, *s);
            if (dl && (dl->_loops || (s->flags & 512))) playTimedLoops(display, dl, &dl->_loops, bytes, length, 0, s->args + 1);
            CAEdgeAntialiasingMask edges = s->flags & 4 ? 0 : kAllEdges;
            float opacity = (!(s->flags & 16) && (s->flags & 64)) ? (float)s->args[5] : 1.0f;
            if (dl) {
                dlSetEdges(dl, edges);
                dlSetOpacity(dl, opacity);
            } else {
                layer.edgeAntialiasingMask = edges;
                layer.opacity = opacity;
            }
            if (s->flags & 16) {
                if (dl) dlSetBorderRgba(dl, 0, NO, NULL);
                else { layer.borderWidth = 0; layer.borderColor = NULL; }
                paintDrawnBox(layer, dl, bounds, s->radii, s->color, s->args[5]);
                break;
            }
            if (dl) {
                dlClearContents(dl);
            } else if (layer.contents) {
                layer.contents = nil;
                layer.contentsGravity = kCAGravityResize;
                layer.contentsRect = CGRectMake(0, 0, 1, 1);
            }
            BOOL hasBg = (s->flags & 2) && !((s->flags & 128) && display.providesTextFields);
            double bw = (s->flags & 128) && display.providesTextFields ? 0 : s->args[0];
            BOOL hasBorder = s->args[0] > 0;
            if (dl) {
                dlSetBgRgba(dl, hasBg, s->color);
                dlSetBorderRgba(dl, bw, hasBorder, s->args + 1);
            } else {
                layer.backgroundColor = hasBg ? srgb(s->color) : NULL;
                layer.borderWidth = bw;
                layer.borderColor = hasBorder ? srgb(s->args + 1) : NULL;
            }
            double radius = 0;
            CACornerMask mask = kAllCorners;
            if (s->flags & 256) {
                CALayer *stencil = [layer.mask isMemberOfClass:CALayer.class] ? layer.mask : CALayer.layer;
                stencil.frame = bounds;
                paintDrawnBox(stencil, nil, bounds, s->radii, (double[]){1, 1, 1, 1}, s->args[5]);
                if (dl) {
                    dlSetCorners(dl, 0, kAllCorners, NO);
                    dlSetClips(dl, NO);
                    dl->_dirty |= LoomDirtyMask;
                } else {
                    applyCorners(layer, 0, kAllCorners, NO);
                    layer.masksToBounds = NO;
                }
                if (layer.mask != stencil) { if (layer.mask) retireObject(layer.mask); layer.mask = stencil; }
            } else if (uniformCorners(s->radii, &radius, &mask) && !((s->flags & 8) && radius > 0)) {
                if (dl) {
                    dlClearMask(dl);
                    dlSetCorners(dl, radius, mask, (s->flags & 1) != 0);
                    dlSetClips(dl, (s->flags & 32) == 0);
                } else {
                    layer.mask = nil;
                    applyCorners(layer, radius, mask, (s->flags & 1) != 0);
                    layer.masksToBounds = (s->flags & 32) == 0;
                }
            } else {
                CAShapeLayer *shapeMask = [layer.mask isKindOfClass:CAShapeLayer.class] ? (CAShapeLayer *)layer.mask : dequeueShape(display);
                shapeMask.frame = bounds;
                CGPathRef path = shape((CGRect){CGPointZero, bounds.size}, s->radii, 0);
                shapeMask.path = path; CGPathRelease(path);
                if (dl) {
                    dlSetCorners(dl, 0, kAllCorners, NO);
                    dlSetClips(dl, NO);
                    if (dl.mask != shapeMask) {
                        if (dl->_dirty & LoomDirtyMask) retireObject(dl.mask);
                        dl.mask = shapeMask;
                    }
                    dl->_dirty |= LoomDirtyMask;
                } else {
                    applyCorners(layer, 0, kAllCorners, NO);
                    layer.masksToBounds = NO;
                    layer.mask = shapeMask;
                }
            }
            break;
        }
        case 15: case 16: case 17: {
            LoomDisplayGradientLayer *gl = [layer isKindOfClass:LoomDisplayGradientLayer.class] ? (LoomDisplayGradientLayer *)layer : nil;
            CAGradientLayer *gradient = (CAGradientLayer *)layer;
            const double (*stops)[5] = (const double (*)[5])bytes;
            size_t total = length / sizeof(*stops);
            BOOL bound = (s->flags & 2) != 0;
            size_t base = !bound && s->args[5] > 0 && s->args[5] <= total ? (size_t)s->args[5] : 0;
            if (base) total = base;
            if (gl && gl->_mBoundSpace && !bound && display.gradientSpace) display.gradientSpace(gl, nil, 0, nil);
            if (gl) gl->_mBoundSpace = bound;
            if (bound) {
                NSString *name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
                if (gl) { gl->_mTwoStop = NO; gl->_mUnitLocs = NO; }
                gradient.locations = nil;
                if (display.gradientSpace && name) display.gradientSpace(gradient, name, (NSInteger)s->args[4], (s->flags & 4) ? @(s->args[5]) : nil);
                else gradient.colors = nil;
            } else if (total == 2 && !(s->args[4] > 1) && stops[0][0] == 0.0 && stops[1][0] == 1.0) {
                if (!gl || !gl->_mTwoStop || memcmp(gl->_mStopRgba, stops[0] + 1, 4 * sizeof(double)) != 0 || memcmp(gl->_mStopRgba + 4, stops[1] + 1, 4 * sizeof(double)) != 0) {
                    gradient.colors = gradientTwoColors(stops[0] + 1, stops[1] + 1);
                    if (gl) {
                        gl->_mTwoStop = YES;
                        memcpy(gl->_mStopRgba, stops[0] + 1, 4 * sizeof(double));
                        memcpy(gl->_mStopRgba + 4, stops[1] + 1, 4 * sizeof(double));
                    }
                }
                if (!gl || !gl->_mUnitLocs) {
                    gradient.locations = unitGradientLocations();
                    if (gl) gl->_mUnitLocs = YES;
                }
            } else {
                NSMutableArray *colors = [NSMutableArray arrayWithCapacity:total];
                NSMutableArray *locations = [NSMutableArray arrayWithCapacity:total];
                for (size_t i = 0; i < total; ++i) {
                    const double *v = stops[i];
                    [colors addObject:(__bridge id)srgb(v + 1)];
                    [locations addObject:@(v[0])];
                }
                if (s->args[4] > 1 && total == 2) {
                    CGColorSpaceRef device = deviceRgbSpace();
                    CGColorRef a = CGColorCreateCopyByMatchingToColorSpace(device,kCGRenderingIntentDefault,(__bridge CGColorRef)colors[0],NULL);
                    CGColorRef b = CGColorCreateCopyByMatchingToColorSpace(device,kCGRenderingIntentDefault,(__bridge CGColorRef)colors[1],NULL);
                    if (a && b && CGColorGetNumberOfComponents(a) == 4 && CGColorGetNumberOfComponents(b) == 4) {
                        const CGFloat *from = CGColorGetComponents(a), *to = CGColorGetComponents(b);
                        [colors removeAllObjects];
                        [locations removeAllObjects];
                        for (NSUInteger i = 0; i < (NSUInteger)s->args[4]; ++i) {
                            CGFloat f = i / (s->args[4]-1), components[4];
                            for (NSUInteger k = 0; k < 4; ++k) components[k] = from[k] + (to[k]-from[k])*f;
                            CGColorRef sample = CGColorCreate(device,components);
                            [colors addObject:CFBridgingRelease(sample)];
                            [locations addObject:@(stops[0][0]+(stops[1][0]-stops[0][0])*f)];
                        }
                    }
                    if (a) CGColorRelease(a);
                    if (b) CGColorRelease(b);
                }
                gradient.colors = colors;
                gradient.locations = locations;
                if (gl) { gl->_mTwoStop = NO; gl->_mUnitLocs = NO; }
            }
            if (gl && (base || gl->_loops)) {
                size_t offset = base * sizeof(*stops);
                playLoops(display, gl, &gl->_loops, base ? bytes + offset : NULL, base ? length - offset : 0);
            }
            CGPoint startPt = CGPointMake(s->args[0], s->args[1]);
            CGPoint endPt = CGPointMake(s->args[2], s->args[3]);
            if (gl) {
                if (!CGPointEqualToPoint(gl->_mStart, startPt)) { gl->_mStart = startPt; gl.startPoint = startPt; }
                if (!CGPointEqualToPoint(gl->_mEnd, endPt)) { gl->_mEnd = endPt; gl.endPoint = endPt; }
                if (gl->_mKind != s->kind) {
                    gl->_mKind = s->kind;
                    if (s->kind == 16) gl.type = kCAGradientLayerRadial;
                    else if (s->kind == 17) {
                        if (@available(macOS 10.14, *)) gl.type = kCAGradientLayerConic;
                        else gl.type = kCAGradientLayerAxial;
                    } else gl.type = kCAGradientLayerAxial;
                }
                double radius = 0;
                CACornerMask mask = kAllCorners;
                if (uniformCorners(s->radii, &radius, &mask) && !((s->flags & 8) && radius > 0)) {
                    if (gl->_mHasMask) { retireObject(gl.mask); gl.mask = nil; gl->_mHasMask = NO; }
                    BOOL smooth = (s->flags & 1) != 0;
                    if (gl->_mRadius != radius) { gl->_mRadius = radius; gl.cornerRadius = radius; }
                    if (gl->_mCorners != mask) { gl->_mCorners = mask; gl.maskedCorners = mask; }
                    if (gl->_mSmooth != smooth) {
                        gl->_mSmooth = smooth;
                        if (@available(macOS 10.15, *)) gl.cornerCurve = smooth ? kCACornerCurveContinuous : kCACornerCurveCircular;
                    }
                    BOOL clips = radius > 0;
                    if (gl->_mClips != clips) { gl->_mClips = clips; gl.masksToBounds = clips; }
                } else {
                    CAShapeLayer *shapeMask = [gl.mask isKindOfClass:CAShapeLayer.class] ? (CAShapeLayer *)gl.mask : dequeueShape(display);
                    CGPathRef path = shape(bounds, s->radii, 0);
                    shapeMask.frame = bounds;
                    shapeMask.path = path;
                    CGPathRelease(path);
                    if (gl->_mRadius != 0) { gl->_mRadius = 0; gl.cornerRadius = 0; }
                    if (gl->_mCorners != kAllCorners) { gl->_mCorners = kAllCorners; gl.maskedCorners = kAllCorners; }
                    if (gl->_mSmooth) {
                        gl->_mSmooth = NO;
                        if (@available(macOS 10.15, *)) gl.cornerCurve = kCACornerCurveCircular;
                    }
                    if (gl->_mClips) { gl->_mClips = NO; gl.masksToBounds = NO; }
                    if (gl.mask != shapeMask) {
                        if (gl->_mHasMask) retireObject(gl.mask);
                        gl.mask = shapeMask;
                    }
                    gl->_mHasMask = YES;
                }
            } else {
                gradient.startPoint = startPt;
                gradient.endPoint = endPt;
                if (s->kind == 16) gradient.type = kCAGradientLayerRadial;
                if (s->kind == 17) {
                    if (@available(macOS 10.14, *)) gradient.type = kCAGradientLayerConic;
                }
                clipSurface(layer,bounds,s);
            }
            break;
        }
        case 26: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            const double (*stages)[6] = (const double (*)[6])bytes;
            NSMutableArray *filters = [NSMutableArray array];
            CIVector *zero = [CIVector vectorWithX:0 Y:0 Z:0 W:0];
            for (size_t i = 0; i < length / sizeof(*stages); ++i) {
                const double *v = stages[i];
                CIFilter *filter;
                switch ((int)v[0]) {
                    case 1:
                        filter = [CIFilter filterWithName:v[1] < 0 ? @"CIMorphologyMinimum" : @"CIMorphologyMaximum"];
                        [filter setValue:@(fabs(v[1])) forKey:kCIInputRadiusKey];
                        break;
                    case 2:
                        filter = [CIFilter filterWithName:@"CIGaussianBlur"];
                        [filter setValue:@(v[1]) forKey:kCIInputRadiusKey];
                        break;
                    case 3:
                        filter = [CIFilter filterWithName:@"CIColorMatrix"];
                        [filter setValue:zero forKey:@"inputRVector"];
                        [filter setValue:zero forKey:@"inputGVector"];
                        [filter setValue:zero forKey:@"inputBVector"];
                        [filter setValue:[CIVector vectorWithX:0 Y:0 Z:0 W:v[1]] forKey:@"inputAVector"];
                        [filter setValue:[CIVector vectorWithX:v[3] Y:v[4] Z:v[5] W:v[2]] forKey:@"inputBiasVector"];
                        break;
                    case 4: filter = [CIFilter filterWithName:@"CIColorClamp"]; break;
                    default: return false;
                }
                if (filter) [filters addObject:filter];
            }
            layer.filters = filters;
            break;
        }
        case 27: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            NSString *name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            layer.compositingFilter = s->flags ? (id)[CIFilter filterWithName:name] : name;
            break;
        }
        case 24: {
            layer.doubleSided = !(s->flags & (1 << 8));
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            CGPoint pivot = CGPointMake(s->args[0],s->args[1]);
            layer.bounds = (CGRect){pivot,bounds.size};
            layer.position = CGPointMake(pivot.x + s->shift[0],pivot.y + s->shift[1]);
            if (dl && (s->flags & 512)) {
                layer.transform = CATransform3DIdentity;
                playTimedLoops(display,dl,&dl->_loops,bytes,length,0,s->radii + 2);
                break;
            }
            if (dl && dl->_loops) playLoops(display,dl,&dl->_loops,NULL,0);
            if (length != 16 * sizeof(double)) return false;
            const double *m = (const double *)bytes;
            layer.transform = (CATransform3D){
                m[0],m[1],m[2],m[3], m[4],m[5],m[6],m[7],
                m[8],m[9],m[10],m[11], m[12],m[13],m[14],m[15]
            };
            break;
        }
        case 25: {
            CAReplicatorLayer *copies = (CAReplicatorLayer *)layer;
            copies.anchorPoint = CGPointMake(0.5,0.5);
            copies.position = CGPointMake(CGRectGetMidX(frame),CGRectGetMidY(frame));
            copies.instanceCount = s->flags;
            CATransform3D transform = CATransform3DMakeTranslation(s->args[0],s->args[1],0);
            transform = CATransform3DRotate(transform,s->args[2],0,0,1);
            copies.instanceTransform = CATransform3DScale(transform,s->args[3],s->args[3],1);
            copies.instanceDelay = s->args[4];
            copies.instanceAlphaOffset = s->args[5];
            break;
        }
        case 23: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            double radius = 0;
            CACornerMask corners = kAllCorners;
            BOOL rounded = uniformCorners(s->radii, &radius, &corners) && !(s->flags & 8);
            applyCorners(layer, rounded ? radius : 0, corners, (s->flags & 1) != 0);
            layer.masksToBounds = YES;
            castShadow(layer, bounds, s, s->args + 3, YES);
            const double *own = length == 7 * sizeof(double) ? (const double *)bytes : NULL;
            layer.opacity = own ? (float)own[0] : 1;
            layer.affineTransform = own ? CGAffineTransformMake(own[1],own[2],own[3],own[4],own[5],own[6]) : CGAffineTransformIdentity;
            NSArray *look = @[@(s->args[0]),@(s->args[1]),@(s->args[2])];
            if ([[layer valueForKey:@"blurLook"] isEqual:look]) break;
            [layer setValue:look forKey:@"blurLook"];
            NSMutableArray *filters = [NSMutableArray array];
            if (s->args[0] > 0) {
                CIFilter *blur = [CIFilter filterWithName:@"CIGaussianBlur"];
                [blur setValue:@(s->args[0]) forKey:kCIInputRadiusKey];
                [filters addObject:blur];
            }
            if (s->args[1] != 1 || s->args[2] != 0) {
                CIFilter *color = [CIFilter filterWithName:@"CIColorControls"];
                [color setValue:@(s->args[1]) forKey:kCIInputSaturationKey];
                [color setValue:@(s->args[2]) forKey:kCIInputBrightnessKey];
                [filters addObject:color];
            }
            layer.backgroundFilters = filters;
            break;
        }
        case wallpaperPattern: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            clipSurface(layer,bounds,s);
            if (!layer.mask) layer.masksToBounds = YES;
            __block id image = nil;
            NSString *name = getObj(display->_prepared, identifier);
            if (!dl || !name || !display.wallpaperImage) return false;
            @autoreleasepool {
                dl->_kept = display.wallpaperImage(name, dl->_kept, bounds.size, ^(CGImageRef picture) {
                    image = (__bridge id)picture;
                });
            }
            NSString *filter = s->args[1] ? @"softLightBlendMode" : nil;
            BOOL dynamic = (s->flags & 128) != 0;
            PatternFit fit = {0};
            NSUInteger count = 0;
            if (image) {
                CGImageRef picture = (__bridge CGImageRef)image;
                size_t width = CGImageGetWidth(picture), height = CGImageGetHeight(picture);
                if (dynamic && loom_ca_pattern_fit) {
                    fit = loom_ca_pattern_fit(s->args[4], s->args[5], width, height, s->flags);
                    count = fit.count;
                } else if (!dynamic && loom_ca_bitmap_info && loom_ca_bitmap_info(0,display->_presentingPage,(uint32_t)s->args[2],width,height).width) {
                    count = length / (4 * sizeof(double));
                }
            }
            NSArray<CALayer *> *kept = wallpaperTiles(layer,YES);
            NSMutableArray<CALayer *> *tiles = [NSMutableArray arrayWithArray:wallpaperTiles(layer,NO)];
            for (NSUInteger i = 0; i < count; i++) {
                double rect[4];
                if (dynamic) {
                    rect[0] = s->args[2] + fit.first[0] + i * fit.first[2];
                    rect[1] = s->args[3] + fit.first[1];
                    rect[2] = fit.first[2];
                    rect[3] = fit.first[3];
                } else {
                    memcpy(rect,bytes + i * sizeof(rect),sizeof(rect));
                }
                CALayer *tile = i < kept.count ? kept[i] : CALayer.layer;
                if (i >= kept.count) tile.name = @"tile";
                tile.frame = CGRectMake(bounds.origin.x + rect[0],bounds.origin.y + rect[1],rect[2],rect[3]);
                if (tile.contents != image) tile.contents = image;
                if (tile.opacity != (float)s->args[0]) tile.opacity = (float)s->args[0];
                if (tile.compositingFilter != filter && ![tile.compositingFilter isEqual:filter]) tile.compositingFilter = filter;
                [tiles addObject:tile];
            }
            if (count != kept.count) layer.sublayers = tiles;
            break;
        }
        case 22: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            if (!(s->args[0] >= 1 && s->args[0] <= UINT32_MAX && s->args[1] >= 1 && s->args[1] <= UINT32_MAX)) return false;
            size_t width = (size_t)s->args[0], height = (size_t)s->args[1];
            if (width != s->args[0] || height != s->args[1] || width > SIZE_MAX / 4 / height || length && length != width * height * 4) return false;
            CALayer *picture = layer.sublayers.firstObject ?: CALayer.layer;
            if (length) {
                CGImageRef image = bgraImage([NSData dataWithBytes:bytes length:length],width,height);
                if (!image) return false;
                picture.contents = (__bridge id)image;
                CGImageRelease(image);
            } else if (!picture.contents) return false;
            picture.frame = CGRectMake(s->args[2],s->args[3],s->args[4],s->args[5]);
            if (!picture.superlayer) [layer addSublayer:picture];
            CAShapeLayer *mask = (CAShapeLayer *)layer.mask ?: CAShapeLayer.layer;
            mask.frame = bounds;
            CGPathRef path = shape(bounds,s->radii,0);
            mask.path = path;
            CGPathRelease(path);
            layer.mask = mask;
            break;
        }
        case 20: case 21: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            else if ([layer isKindOfClass:LoomDisplayShapeLayer.class]) ((LoomDisplayShapeLayer *)layer)->_usedPath = YES;
            NSMutableArray *dash = nil;
            CGPathRef path = displayPath(s, bytes, length, &dash);
            CAShapeLayer *shape = (CAShapeLayer *)layer;
            if (s->kind == 21) {
                shape = (CAShapeLayer *)layer.mask ?: CAShapeLayer.layer;
                shape.frame = bounds;
                if (layer.mask != shape) layer.mask = shape;
            }
            if ((s->flags & 1) && !CGPathIsEmpty(path)) {
                CGRect box = CGPathGetPathBoundingBox(path);
                Placement p = loom_ca_path_fit(box.origin.x,box.origin.y,box.size.width,box.size.height,bounds.size.width,bounds.size.height);
                CGAffineTransform fit = CGAffineTransformMake(p.scale,0,0,p.scale,p.x,p.y);
                CGPathRef fitted = CGPathCreateCopyByTransformingPath(path,&fit);
                shape.path = fitted;
                CGPathRelease(fitted);
            } else shape.path = path;
            CGPathRelease(path);
            shape.fillRule = s->flags & 2 ? kCAFillRuleEvenOdd : kCAFillRuleNonZero;
            shape.fillColor = s->flags & 4 ? srgb(s->color) : NULL;
            shape.strokeColor = s->flags & 8 ? srgb(s->radii) : NULL;
            if (s->flags & 8) {
                shape.lineWidth = s->args[0];
                shape.strokeStart = s->args[1];
                shape.strokeEnd = s->args[2];
                shape.lineDashPhase = s->args[3];
                shape.miterLimit = s->args[4] > 0 ? s->args[4] : 10;
                shape.lineDashPattern = dash;
                uint32_t cap = (s->flags >> 4) & 3, join = (s->flags >> 6) & 3;
                shape.lineCap = cap == 1 ? kCALineCapRound : cap == 2 ? kCALineCapSquare : kCALineCapButt;
                shape.lineJoin = join == 1 ? kCALineJoinRound : join == 2 ? kCALineJoinBevel : kCALineJoinMiter;
            }
            if (s->kind == 20) playLoops(display,shape,&((LoomDisplayShapeLayer *)shape)->_loops,bytes,length);
            else if (dl) playTimedLoops(display,shape,&dl->_loops,bytes,length,0,(s->flags & 8) ? NULL : s->args + 4);
            break;
        }
        case 34: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            if (length != 9 * sizeof(double)) return false;
            const double *v = (const double *)bytes;
            BOOL vertical = (s->flags & 2) != 0;
            BOOL isStatic = (s->flags & 4) != 0;
            BOOL smooth = (s->flags & 1) != 0;
            BOOL forcePath = (s->flags & 8) != 0;
            CGFloat bandLen = s->args[0], duration = s->args[1];
            CGFloat areaW = s->args[2], areaH = s->args[3];
            CGFloat ox = s->args[4], oy = v[0], scale = MAX(1.0, s->args[5]);
            layer.backgroundColor = srgb(s->color);
            double radius = 0;
            CACornerMask all = kCALayerMinXMinYCorner | kCALayerMaxXMinYCorner | kCALayerMinXMaxYCorner | kCALayerMaxXMaxYCorner;
            CACornerMask mask = all;
            BOOL uniform = uniformCorners(s->radii, &radius, &mask);
            if (uniform && radius > 0 && !smooth && !forcePath && mask == all) {
                CGImageRef corner = shimmerCornerImage(radius, scale);
                if (corner) {
                    CALayer *cornerMask = layer.mask ?: CALayer.layer;
                    cornerMask.frame = bounds;
                    cornerMask.contents = (__bridge id)corner;
                    cornerMask.contentsScale = scale;
                    CGFloat n = CGImageGetWidth(corner), c = (n - 1) / 2;
                    cornerMask.contentsCenter = CGRectMake(c / n, c / n, 1 / n, 1 / n);
                    CGImageRelease(corner);
                    applyCorners(layer, 0, all, NO);
                    layer.masksToBounds = NO;
                    layer.mask = cornerMask;
                } else {
                    clipSurface(layer, bounds, s);
                    if (!layer.mask) layer.masksToBounds = YES;
                }
            } else {
                clipSurface(layer, bounds, s);
                if (!layer.mask) layer.masksToBounds = YES;
            }
            CALayer *bandLayer = layer.sublayers.firstObject ?: CALayer.layer;
            bandLayer.frame = vertical ? CGRectMake(-ox, -oy - bandLen, areaW, bandLen) : CGRectMake(-ox - bandLen, -oy, bandLen, areaH);
            bandLayer.contentsScale = scale;
            CGImageRef bandImg = shimmerBandImage(v + 5, v + 1, bandLen, vertical);
            bandLayer.contents = (__bridge id)bandImg;
            if (bandImg) CGImageRelease(bandImg);
            CGFloat travel = (vertical ? areaH : areaW) + bandLen;
            CABasicAnimation *move = [CABasicAnimation animationWithKeyPath:vertical ? @"position.y" : @"position.x"];
            move.fromValue = @0;
            move.toValue = @(travel);
            move.duration = duration;
            move.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut];
            move.additive = YES;
            CAAnimation *anim = move;
            if (isStatic) {
                CAAnimationGroup *group = [CAAnimationGroup animation];
                group.animations = @[move];
                group.duration = MAX(2.0, duration);
                group.repeatCount = INFINITY;
                anim = group;
            } else {
                move.fillMode = kCAFillModeForwards;
                move.repeatCount = INFINITY;
                move.beginTime = 1;
            }
            anim.removedOnCompletion = NO;
            [bandLayer addAnimation:anim forKey:@"shimmer"];
            if (!bandLayer.superlayer) layer.sublayers = @[bandLayer];
            break;
        }
        case 33: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            CAGradientLayer *mask = (CAGradientLayer *)layer.mask ?: CAGradientLayer.layer;
            mask.startPoint = CGPointMake(0, 0.5);
            mask.endPoint = CGPointMake(1, 0.5);
            mask.colors = @[(__bridge id)[NSColor colorWithWhite:0 alpha:s->color[0]].CGColor,
                            (__bridge id)[NSColor colorWithWhite:0 alpha:s->color[1]].CGColor,
                            (__bridge id)[NSColor colorWithWhite:0 alpha:s->color[2]].CGColor];
            mask.locations = @[@(s->radii[0]), @(s->radii[1]), @(s->radii[2])];
            CABasicAnimation *motion;
            if (s->flags & 2) {
                mask.frame = bounds;
                motion = [CABasicAnimation animationWithKeyPath:@"locations"];
                motion.fromValue = @[@(s->args[0]), @(s->args[1]), @(s->args[2])];
                motion.toValue = @[@(s->args[3]), @(s->args[4]), @(s->args[5])];
            } else {
                mask.bounds = CGRectMake(0,0,s->args[2],s->args[3]);
                mask.position = CGPointMake(s->args[0],s->args[1]);
                motion = [CABasicAnimation animationWithKeyPath:@"position.x"];
                motion.additive = YES;
                motion.fromValue = @0;
                motion.toValue = @(s->args[4]);
            }
            if (s->radii[3] > 0) {
                motion.duration = s->radii[3];
                if (s->flags != 3) motion.timingFunction = [CAMediaTimingFunction functionWithName:s->flags ? kCAMediaTimingFunctionEaseInEaseOut : kCAMediaTimingFunctionEaseOut];
                motion.repeatCount = INFINITY;
                motion.removedOnCompletion = NO;
                [mask addAnimation:motion forKey:@"sweep"];
            } else {
                [mask removeAnimationForKey:@"sweep"];
            }
            layer.mask = mask;
            break;
        }
        case 19: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            if (!layer.mask) {
                layer.mask = CALayer.layer;
                layer.mask.anchorPoint = CGPointZero;
            }
            layer.mask.bounds = bounds;
            layer.mask.position = bounds.origin;
            break;
        }
        case particleImage: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            NSString *name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
            CALayer *art = layer.sublayers.firstObject ?: CALayer.layer;
            if (!art.superlayer) [layer addSublayer:art];
            art.hidden = YES;
            if (name && display.maskImage) display.maskImage(name, ^(CGImageRef image) {
                if (s->flags & 2) {
                    art.bounds = (CGRect){CGPointZero, bounds.size};
                    art.position = CGPointMake(CGRectGetMidX(bounds), CGRectGetMidY(bounds));
                    art.affineTransform = CGAffineTransformMakeRotation(s->args[0]);
                } else {
                    CGFloat w = CGImageGetWidth(image) * s->args[0], h = CGImageGetHeight(image) * s->args[0];
                    if (!(w > 0 && h > 0 && w <= 1e7 && h <= 1e7)) return;
                    art.affineTransform = CGAffineTransformIdentity;
                    art.frame = CGRectMake((bounds.size.width-w)/2, (bounds.size.height-h)/2, w, h);
                }
                art.hidden = NO;
                art.opacity = s->color[3];
                if (s->flags & 1) {
                    double rgb[4] = {s->color[0], s->color[1], s->color[2], 1.};
                    art.backgroundColor = srgb(rgb);
                    art.contents = nil;
                    CALayer *mask = art.mask ?: CALayer.layer;
                    mask.frame = art.bounds;
                    mask.contents = (__bridge id)image;
                    art.mask = mask;
                } else {
                    art.mask = nil;
                    art.backgroundColor = nil;
                    art.contents = (__bridge id)image;
                }
            });
            break;
        }
        case 32:
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            return displayScenePicture(layer,bytes,length,s->args[0],s->args[1]);
        case 18: {
            CALayer *mask = getLayer(display->_prepared, identifier);
            mask.frame = bounds;
            if (dl) {
                if (dl->_dirty & LoomDirtyMask) retireObject(dl.mask);
                dl->_dirty |= LoomDirtyMask;
            }
            layer.mask = mask;
            break;
        }
        case 14: {
            roundedMask(display,layer,bounds,s->radii[0]);
            layer.mask.contentsScale = s->args[5] > 0 ? s->args[5] : 1;
            if (dl) dl->_dirty |= LoomDirtyMask;
            break;
        }
        case 5:
            if (dl) dlSetOpacity(dl, (float)s->args[0]);
            else layer.opacity = s->args[0];
            if (dl) playTimedLoops(display, dl, &dl->_loops, bytes, length, 0, s->radii + 2);
            break;
        case 6: {
            layer.zPosition = s->radii[0];
            layer.doubleSided = !(s->flags & (1 << 8));
            layer.anchorPoint = CGPointMake(s->color[0], s->color[1]);
            CGFloat dx = bounds.size.width * s->color[0], dy = bounds.size.height * s->color[1];
            layer.affineTransform = CGAffineTransformMake(s->args[0],s->args[1],s->args[2],s->args[3],
                s->args[4] + (s->args[0] - 1) * dx + s->args[2] * dy, s->args[5] + s->args[1] * dx + (s->args[3] - 1) * dy);
            if (dl) {
                dl->_dirty |= LoomDirtyTransform;
                dlSetEdges(dl, s->flags & 4 ? 0 : kAllEdges);
                dlSetOpacity(dl, s->flags & 64 ? (float)s->color[3] : 1.0f);
            } else {
                layer.opacity = s->flags & 64 ? s->color[3] : 1;
            }
            CAAnimationGroup *clip = s->flags & resizeBottom ? (id)[getLayer(display->_layers, (uint64_t)s->radii[1]) animationForKey:@"loom.resize.clip"] : nil;
            CABasicAnimation *resize = (id)clip.animations.firstObject;
            if (resize) {
                if (dl && dl->_loops) playTimedLoops(display, dl, &dl->_loops, NULL, 0, 0, NULL);
                if ([resize.fromValue rectValue].origin.y != [resize.toValue rectValue].origin.y) {
                    [layer removeAnimationForKey:@"loom.resize.follow"];
                    break;
                }
                CABasicAnimation *follow = [CABasicAnimation animationWithKeyPath:@"position.y"];
                follow.additive = YES;
                follow.fromValue = @([resize.fromValue rectValue].size.height - [resize.toValue rectValue].size.height);
                follow.toValue = @0;
                follow.duration = resize.duration;
                follow.timingFunction = resize.timingFunction;
                [layer addAnimation:follow forKey:@"loom.resize.follow"];
            } else if (dl) playTimedLoops(display, dl, &dl->_loops, bytes, length, 0, s->radii + 2);
            break;
        }
        case 8: {
            if (dl) dl->_dirty |= LoomDirtyUnpoolable;
            NSNumber *radius = @(s->args[0]);
            if ([[layer valueForKey:@"loomBlurRadius"] isEqual:radius]) break;
            [layer setValue:radius forKey:@"loomBlurRadius"];
            id filter = [NSClassFromString(@"CAFilter") filterWithType:@"gaussianBlur"];
            [filter setValue:radius forKey:@"inputRadius"];
            layer.filters = filter ? @[filter] : @[]; break;
        }
        default: {
            if (s->kind == LoomMacResourcePicture) {
                float opacity = s->flags & 64 ? (float)s->args[0] : 1.0f;
                if (dl) dlSetOpacity(dl, opacity);
                else layer.opacity = opacity;
            }
            if (dl && s->kind == LoomMacResourceText) dl->_changesText = (s->flags & 8192) != 0;
            id prepared = getObj(display->_prepared, identifier);
            if ([prepared isKindOfClass:LoomMacImagePaint.class]) {
                LoomMacImagePaint *p = prepared;
                if (s->kind == LoomMacResourcePicture && s->args[1] > 0 && p->_image && !p->_overlay && layer.contents && layer.contents != (__bridge id)p->_image) {
                    changePicture(layer, (__bridge id)p->_image, s->args[1]);
                    if (dl) dl->_dirty |= LoomDirtyUnpoolable;
                }
                CAEdgeAntialiasingMask edges = (p->_antialiased || s->radii[0] > 0) ? kAllEdges : 0;
                if (dl) {
                    BOOL pair = p->_overlayScale > 0 && (s->flags & 128);
                    if (!p->_mount) detachInline(display, dl);
                    if (!pair && (dl->_dirty & LoomDirtyCheckmark)) releasePaint(dl);
                    if ((dl->_dirty & LoomDirtySublayers) && !dl->_inlineMedia && !(dl->_dirty & LoomDirtyCheckmark)) {
                        dl.sublayers = nil;
                        dl->_dirty &= ~LoomDirtySublayers;
                    }
                    CGRect unit = CGRectMake(0, 0, 1, 1);
                    if (!CGRectEqualToRect(dl->_mContentsRect, unit)) {
                        dl->_mContentsRect = unit;
                        dl.contentsRect = unit;
                    }
                    dlSetEdges(dl, edges);
                    if (dl->_mScale != p->_scale) { dl->_mScale = p->_scale; dl.contentsScale = p->_scale; }
                    if (dl->_mGravity != p->_gravity && ![dl->_mGravity isEqualToString:p->_gravity]) {
                        dl->_mGravity = p->_gravity;
                        dl.contentsGravity = p->_gravity;
                    }
                    dlSetClips(dl, p->_clips || s->radii[0] > 0);
                    if (!CGRectEqualToRect(dl->_mCenter, p->_center)) { dl->_mCenter = p->_center; dl.contentsCenter = p->_center; }
                    if (pair) {
                        updateCheckmark(dl, p, (s->flags & 256) != 0);
                        playLoops(display, dl.sublayers.firstObject, &dl->_loops, bytes, length);
                        dl.contents = (__bridge id)p->_image;
                        dl->_kept = dl.sublayers.firstObject;
                        dl->_dirty |= LoomDirtyCheckmark;
                    } else {
                        if (p->_paint && s->kind == LoomMacResourcePicture) {
                            @autoreleasepool { dl->_kept = p->_paint(dl, dl->_kept); }
                        } else dl->_kept = p->_paint ? p->_paint(dl, dl->_kept) : nil;
                        if (p->_mount) dl->_inlineMedia = p->_mount(dl, dl->_inlineMedia, s->flags & 3);
                    }
                    if (s->kind == LoomMacResourceText && (p->_reveal || dl.mask)) revealText(display, dl, p, s);
                    if (dl->_kept || dl->_inlineMedia) dl->_dirty |= LoomDirtySublayers;
                    if (!dl->_kept) {
                        if (p->_job >= 0) {
                            if (display.bindDeferredPaint) display.bindDeferredPaint(p->_job, dl);
                        } else {
                            dl.contents = (__bridge id)p->_image;
                        }
                    }
                    dl->_dirty |= LoomDirtyContents;
                    dlSetCorners(dl, s->radii[0], kAllCorners, NO);
                } else {
                    if (layer.sublayers.count) layer.sublayers = nil;
                    if (layer.edgeAntialiasingMask != edges) layer.edgeAntialiasingMask = edges;
                    if (layer.contentsScale != p->_scale) layer.contentsScale = p->_scale;
                    if (layer.contentsGravity != p->_gravity) layer.contentsGravity = p->_gravity;
                    BOOL clips = p->_clips || s->radii[0] > 0;
                    if (layer.masksToBounds != clips) layer.masksToBounds = clips;
                    if (!CGRectEqualToRect(layer.contentsCenter, p->_center)) layer.contentsCenter = p->_center;
                    if (p->_paint) {
                        p->_paint(layer, nil);
                    } else if (p->_job >= 0) {
                        if (display.bindDeferredPaint) display.bindDeferredPaint(p->_job, layer);
                    } else {
                        layer.contents = (__bridge id)p->_image;
                    }
                    layer.cornerRadius = s->radii[0];
                }
                break;
            }
            if (dl) {
                detachInline(display, dl);
                releasePaint(dl);
                dlClearContents(dl);
                dlSetEdges(dl, kAllEdges);
            } else if (layer.contents) {
                layer.contents = nil;
                layer.contentsGravity = kCAGravityResize;
                layer.contentsCenter = CGRectMake(0, 0, 1, 1);
            }
            CALayer *content = prepared;
            if (!content) {
                CATextLayer *text = CATextLayer.layer;
                text.contentsScale = s->args[5];
                text.allowsFontSubpixelQuantization = YES;
                text.font = (__bridge CFTypeRef)[NSFont systemFontOfSize:s->args[0] weight:s->args[1]];
                text.fontSize = s->args[0];
                text.foregroundColor = srgb(s->color);
                text.string = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
                text.alignmentMode = s->flags == 2 ? kCAAlignmentRight : s->flags == 1 ? kCAAlignmentCenter : kCAAlignmentLeft;
                text.wrapped = s->args[2] <= 0;
                if (s->args[2] > 0) text.truncationMode = kCATruncationEnd;
                content = text;
            }
            BOOL holds = holdsGlassContent(s);
            if (s->kind == LoomMacResourceGlass) {
                [content setValue:s->flags & 2 ? @(s->args[4]) : nil forKey:@"loomGlassRadius"];
                if (!holds) {
                    [getLayer(display->_inputs, identifier) removeFromSuperlayer];
                    removeObj(display->_inputs, identifier);
                }
            }
            if (holds || s->kind == shaderGroup || s->kind == displacementGroup || s->kind == LoomMacResourceGlassGroup) {
                if (dl) dl->_dirty |= LoomDirtyUnpoolable;
                if (!display->_inputs) display->_inputs = CFDictionaryCreateMutable(NULL, 8, NULL, &kCFTypeDictionaryValueCallBacks);
                CALayer *input = getLayer(display->_inputs, identifier) ?: CALayer.layer;
                input.anchorPoint = CGPointZero;
                input.bounds = inputBounds(s);
                input.position = CGPointZero;
                CALayer *source = getLayer(display->_preparedSources, identifier);
                if (holds) {
                    source = content;
                    input.name = glassInput;
                    if (s->kind == LoomMacResourceGlassGroup) [content setValue:@(s->args[0]) forKey:@"loomGlassSpacing"];
                } else if (s->kind == LoomMacResourceGlassGroup) {
                    source = content;
                    input.bounds = bounds;
                } else if (s->kind == displacementGroup) {
                    source = content;
                    input.bounds = CGRectMake(s->args[0], s->args[1], s->args[2], s->args[3]);
                    input.position = CGPointMake(s->args[0] - s->frame[0], s->args[1] - s->frame[1]);
                    input.name = @"loom.displacementMap";
                    input.zPosition = -1;
                }
                if (input.superlayer != source) {
                    if (s->kind == displacementGroup) [source insertSublayer:input atIndex:0];
                    else [source addSublayer:input];
                }
                setObj(display->_inputs, identifier, input);
            }
            if (s->kind >= LoomMacResourceText && s->kind <= LoomMacResourceVector && s->kind != LoomMacResourceMedia) {
                CALayer *item = content.sublayers.firstObject;
                if (item) {
                    item.backgroundColor = NULL;
                    item.cornerRadius = 0;
                    item.borderWidth = 0;
                    item.borderColor = NULL;
                    item.mask = nil;
                    if (s->kind == LoomMacResourceText) item.masksToBounds = NO;
                    BOOL dirty = NO;
                    for (CALayer *sub in item.sublayers) {
                        NSString *cls = NSStringFromClass(sub.class);
                        if ([sub isKindOfClass:CAGradientLayer.class]
                            || [cls hasSuffix:@"LoomBorderLayer"]
                            || [cls hasSuffix:@"LoomBoxFillLayer"]
                            || [cls hasSuffix:@"LoomWallpaperLayer"]) {
                            dirty = YES;
                            break;
                        }
                    }
                    if (dirty) {
                        NSMutableArray<CALayer *> *keep = [NSMutableArray array];
                        for (CALayer *sub in item.sublayers) {
                            NSString *cls = NSStringFromClass(sub.class);
                            if (![sub isKindOfClass:CAGradientLayer.class]
                                && ![cls hasSuffix:@"LoomBorderLayer"]
                                && ![cls hasSuffix:@"LoomBoxFillLayer"]
                                && ![cls hasSuffix:@"LoomWallpaperLayer"]) {
                                [keep addObject:sub];
                            }
                        }
                        item.sublayers = keep;
                    }
                }
            }
            if (s->kind == LoomMacResourceGlass) {
                content.bounds = bounds;
                content.opacity = 1 - s->args[3];
                content.position = CGPointMake(bounds.size.width * content.anchorPoint.x, bounds.size.height * content.anchorPoint.y);
                if (oldSize.height) resizeFromBottom(content, oldSize, *s);
                if (s->args[0] != 0 && display.glassPress) display.glassPress(content, s->args[0], s->args[1], s->args[2]);
            } else {
                content.frame = bounds;
            }
            if (layer.sublayers.count != 1 || layer.sublayers.firstObject != content) {
                layer.sublayers = @[content];
            }
            if (dl) {
                dl->_dirty |= LoomDirtySublayers;
                dlSetCorners(dl, s->radii[0], kAllCorners, NO);
                dlSetClips(dl, s->radii[0] > 0);
            } else {
                layer.cornerRadius = s->radii[0];
                layer.masksToBounds = s->radii[0] > 0;
            }
            break;
        }
    }
    return true;
}

- (NSArray<CALayer *> *)layersInsidePage:(uint64_t)page node:(uint32_t)node ordinal:(uint32_t)ordinal {
    _found = nil;
    if (!NSThread.isMainThread || !_handle || !loom_ca_inside) return @[];
    loom_ca_inside(_handle,page,node,ordinal,(uintptr_t)(__bridge void *)self,apply);
    NSArray<CALayer *> *found = _found ?: @[];
    _found = nil;
    return found;
}

- (BOOL)slidePage:(uint64_t)page scroll:(uint32_t)scroll distance:(double)distance scale:(CGFloat)scale {
    return NSThread.isMainThread && _handle && loom_ca_slide && loom_ca_slide(_handle,page,scroll,distance,scale,(uintptr_t)(__bridge void *)self,apply);
}

- (LoomMacDisplayResult)presentPage:(uint64_t)page scale:(CGFloat)scale {
    _fallbackReason = nil;
    if (!_enabled) _fallbackReason = @"Rust UI is switched off";
    else if (!NSThread.isMainThread) _fallbackReason = @"Core Animation requires the main thread";
    else if (!loom_ca_open_direct || !loom_ca_present || !loom_bridge_free) _fallbackReason = @"Mac display bridge is unavailable";
    else {
        if (!_handle) _handle = loom_ca_open_direct().id;
        _presentingPage = page;
        CALayer *content = contentLayer(_root);
        content.bounds = (CGRect){content.bounds.origin,_root.bounds.size};
        uint32_t result = loom_ca_present(_handle,page,scale,(uintptr_t)(__bridge void *)self,apply);
        if (result < 2) return result;
        if (!_fallbackReason) _fallbackReason = @"Unsupported drawing command or unavailable page handle";
    }
    return LoomMacDisplayResultFallback;
}
@end
