#if DEBUG || LOOM_BENCH || LOOM_PORTABLE
  import LoomCore
  import LoomGeometry

  protocol GPUIParticleTexture: AnyObject {
    var width: Int { get }
    var height: Int { get }
  }

  extension GPUIParticleCell {
    init(
      birthRate: Float, lifetime: Float, lifetimeRange: Float, emitterBirthRate: Float,
      emitterLifetime: Float
    ) {
      self.init()
      self.birthRate = max(0, CGFloat(birthRate * emitterBirthRate))
      self.lifetime = max(0, CGFloat(lifetime * emitterLifetime))
      self.lifetimeRange = CGFloat(lifetimeRange * emitterLifetime)
    }
  }

  struct GPUIParticleSample<Image: GPUIParticleTexture> {
    private(set) var source = GPUIParticleSource()
    private(set) var images: [Image?] = []

    init(
      position: CGPoint, size: CGSize, shape: String, outline: Bool, rects: [CGRect], seed: UInt64
    ) {
      source.position = position
      source.size = size
      source.shape = LoomParticles.Shape(named: shape)
      source.outline = outline
      source.rects = rects.filter { $0.width > 0 && $0.height > 0 }
      source.seed = seed
    }

    mutating func append(
      _ cell: GPUIParticleCell, image: Image?, contentsScale: CGFloat, velocity: CGFloat,
      scale: CGFloat, curves: [GPUIParticleCurve]
    ) {
      var cell = cell
      if let image {
        let density = max(contentsScale, 0.01)
        cell.size = CGSize(
          width: CGFloat(image.width) / density, height: CGFloat(image.height) / density)
      }
      cell.velocity *= velocity
      cell.velocityRange *= velocity
      cell.scale *= scale
      cell.scaleRange *= scale
      cell.scaleSpeed *= scale
      cell.curves = curves + cell.curves
      source.cells.append(cell)
      images.append(image)
    }
  }

  final class GPUIParticleRuns<Emitter: AnyObject, Image: GPUIParticleTexture> {
    private final class Entry {
      weak var emitter: Emitter?
      var run: GPUIParticleRun
      var images: [Image?] = []
      var isWoken = false

      init(_ emitter: Emitter, at now: CGFloat) {
        self.emitter = emitter
        run = GPUIParticleRun(at: now)
      }
    }

    private var entries: [ObjectIdentifier: Entry] = [:]
    private var frames = 0

    func beginFrame() {
      frames &+= 1
      if frames % 120 == 0 { entries = entries.filter { $0.value.emitter != nil } }
    }

    func restarted(isEmitting: (Emitter) -> Bool) -> [ObjectIdentifier] {
      var restarted: [ObjectIdentifier] = []
      for (id, entry) in entries where entry.run.end != nil {
        guard let emitter = entry.emitter else { continue }
        let emits = isEmitting(emitter)
        if emits && !entry.isWoken { restarted.append(id) }
        entry.isWoken = emits
      }
      return restarted
    }

    func particles(of emitter: Emitter, at now: CGFloat, sample: GPUIParticleSample<Image>) -> (
      images: [Image?], particles: [GPUIParticle], isLive: Bool
    ) {
      let id = ObjectIdentifier(emitter)
      let entry: Entry
      if let known = entries[id], known.emitter === emitter {
        entry = known
      } else {
        entry = Entry(emitter, at: now)
        entries[id] = entry
      }
      entry.run.advance(sample.source, to: now)
      entry.isWoken = false
      if entry.run.end == nil { entry.images = sample.images }
      return (entry.images, entry.run.particles(at: now), entry.run.isLive(at: now))
    }
  }

  struct GPUIParticleTintCache<Image: GPUIParticleTexture> {
    private struct Key: Hashable {
      let image: ObjectIdentifier
      let tint: UInt32
    }

    private var tinted: [Key: (source: Image, made: Image)] = [:]
    private var order: [Key] = []

    mutating func image(_ image: Image, tinted tint: UInt32, draw: (UInt32) -> Image?) -> Image? {
      guard tint != 0xFFFF_FFFF else { return image }
      let key = Key(image: ObjectIdentifier(image), tint: tint & 0xF8F8_F800)
      if let known = tinted[key], known.source === image { return known.made }
      let width = image.width
      let height = image.height
      guard width > 0, height > 0, width <= 262_144 / height, let made = draw(key.tint) else {
        return nil
      }
      tinted[key] = (image, made)
      order.append(key)
      if order.count > 128 { tinted[order.removeFirst()] = nil }
      return made
    }
  }
#endif
