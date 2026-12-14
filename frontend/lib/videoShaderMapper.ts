import type { ClipEffects, ClipTransform } from '@/types/nle';

const VERTEX_SHADER_SRC = `
  attribute vec2 a_position;
  attribute vec2 a_texCoord;
  varying vec2 v_texCoord;
  uniform mat3 u_matrix;
  void main() {
    vec3 pos = u_matrix * vec3(a_position, 1.0);
    gl_Position = vec4(pos.xy, 0.0, 1.0);
    v_texCoord = a_texCoord;
  }
`;

const FRAGMENT_SHADER_SRC = `
  precision mediump float;
  varying vec2 v_texCoord;
  uniform sampler2D u_image;
  uniform sampler2D u_matte;
  uniform float u_hasMatte;
  uniform float u_brightness;
  uniform float u_contrast;
  uniform float u_saturation;
  uniform float u_temperature;
  uniform float u_highlights;
  uniform float u_shadows;
  uniform float u_vignette;
  uniform float u_opacity;

  // Chroma Key Uniforms
  uniform float u_chromaKeyEnabled;
  uniform vec3 u_chromaKeyColor;
  uniform float u_chromaSimilarity;
  uniform float u_chromaSmoothness;

  vec3 adjustTemperature(vec3 color, float temp) {
    color.r += temp * 0.003;
    color.b -= temp * 0.003;
    return clamp(color, 0.0, 1.0);
  }

  void main() {
    vec4 texColor = texture2D(u_image, v_texCoord);
    vec3 color = texColor.rgb;
    float alpha = texColor.a;

    // Neural matte (CorridorKey): multiply straight alpha by the luma matte.
    if (u_hasMatte > 0.5) {
      alpha *= texture2D(u_matte, v_texCoord).r;
    }

    // Chroma Key (Green/Blue Screen Removal)
    if (u_chromaKeyEnabled > 0.5) {
      float distance = distance(color, u_chromaKeyColor);
      float keyAlpha = smoothstep(u_chromaSimilarity, u_chromaSimilarity + u_chromaSmoothness, distance);
      alpha *= keyAlpha;
    }

    // Brightness & Highlights
    float b = 1.0 + u_brightness / 100.0 + (u_highlights / 200.0);
    color *= b;

    // Contrast & Shadows
    float c = 1.0 + u_contrast / 100.0 + (u_shadows / 200.0);
    color = (color - 0.5) * c + 0.5;

    // Saturation
    float luma = dot(color, vec3(0.299, 0.587, 0.114));
    float s = 1.0 + u_saturation / 100.0;
    color = mix(vec3(luma), color, s);

    // Temperature
    if (u_temperature != 0.0) {
      color = adjustTemperature(color, u_temperature);
    }

    // Vignette
    if (u_vignette > 0.0) {
      vec2 uv = v_texCoord - 0.5;
      float dist = length(uv);
      float vignetteVal = smoothstep(0.8, 0.8 - (u_vignette / 100.0) * 0.5, dist);
      color *= vignetteVal;
    }

    gl_FragColor = vec4(clamp(color, 0.0, 1.0), alpha * u_opacity);
  }
`;

/**
 * sourceAspectOf - Returns width/height of any texture source, or undefined.
 */
export function sourceAspectOf(
  source: HTMLVideoElement | VideoFrame | HTMLImageElement | HTMLCanvasElement,
): number | undefined {
  if (typeof VideoFrame !== 'undefined' && source instanceof VideoFrame) {
    return source.codedWidth > 0 && source.codedHeight > 0
      ? source.codedWidth / source.codedHeight
      : undefined;
  }
  if (typeof HTMLCanvasElement !== 'undefined' && source instanceof HTMLCanvasElement) {
    return source.width > 0 && source.height > 0 ? source.width / source.height : undefined;
  }
  if ('naturalWidth' in source) {
    const img = source as HTMLImageElement;
    return img.naturalWidth > 0 && img.naturalHeight > 0
      ? img.naturalWidth / img.naturalHeight
      : undefined;
  }
  if ('videoWidth' in source) {
    const video = source as HTMLVideoElement;
    return video.videoWidth > 0 && video.videoHeight > 0
      ? video.videoWidth / video.videoHeight
      : undefined;
  }
  return undefined;
}

/**
 * computeFitScale - Quad scale factors preserving aspect. `fit` letterboxes,
 * `fill` covers/crops. Unknown aspect -> unit scale (full-frame quad).
 */
export function computeFitScale(
  sourceAspect: number | undefined,
  canvasWidth: number,
  canvasHeight: number,
  fitMode: 'fit' | 'fill',
): { x: number; y: number } {
  if (
    !sourceAspect ||
    !Number.isFinite(sourceAspect) ||
    sourceAspect <= 0 ||
    canvasWidth <= 0 ||
    canvasHeight <= 0
  ) {
    return { x: 1, y: 1 };
  }
  const ratio = sourceAspect / (canvasWidth / canvasHeight);
  if (fitMode === 'fit') {
    return ratio > 1 ? { x: 1, y: 1 / ratio } : { x: ratio, y: 1 };
  }
  return ratio > 1 ? { x: ratio, y: 1 } : { x: 1, y: 1 / ratio };
}

export interface ChromaKeySettings {
  enabled: boolean;
  keyColor: [number, number, number]; // RGB 0..1
  similarity: number; // 0.1 to 0.8
  smoothness: number; // 0.01 to 0.3
}

export class WebGLVideoRenderer {
  private gl: WebGLRenderingContext;
  private program: WebGLProgram;
  private positionBuffer: WebGLBuffer | null = null;
  private texCoordBuffer: WebGLBuffer | null = null;
  private texture: WebGLTexture | null = null;
  private matteTexture: WebGLTexture | null = null;
  // ponytail: cached uniform locations — avoid string-based getUniformLocation per frame
  private u: Record<string, WebGLUniformLocation | null> = {};
  // ponytail: reusable matrix scratch — avoids alloc per frame
  private scratchMatrix = new Float32Array(9);

  constructor(canvas: HTMLCanvasElement) {
    const gl = canvas.getContext('webgl', { alpha: true, premultipliedAlpha: false });
    if (!gl) {
      throw new Error('WebGL not supported');
    }
    this.gl = gl;
    this.program = this.initShaderProgram(VERTEX_SHADER_SRC, FRAGMENT_SHADER_SRC);
    // Cache all uniform locations once after link
    const names = [
      'u_brightness',
      'u_contrast',
      'u_saturation',
      'u_temperature',
      'u_highlights',
      'u_shadows',
      'u_vignette',
      'u_opacity',
      'u_chromaKeyEnabled',
      'u_chromaKeyColor',
      'u_chromaSimilarity',
      'u_chromaSmoothness',
      'u_matrix',
      'u_image',
      'u_matte',
      'u_hasMatte',
    ];
    for (const n of names) this.u[n] = gl.getUniformLocation(this.program, n);
    this.initBuffers();
    this.initTexture();
  }

  private initShaderProgram(vsSource: string, fsSource: string): WebGLProgram {
    const gl = this.gl;
    const vertexShader = this.loadShader(gl.VERTEX_SHADER, vsSource);
    const fragmentShader = this.loadShader(gl.FRAGMENT_SHADER, fsSource);
    const program = gl.createProgram()!;
    gl.attachShader(program, vertexShader);
    gl.attachShader(program, fragmentShader);
    gl.linkProgram(program);

    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error('Unable to initialize the shader program: ' + gl.getProgramInfoLog(program));
    }
    return program;
  }

  private loadShader(type: number, source: string): WebGLShader {
    const gl = this.gl;
    const shader = gl.createShader(type)!;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      const info = gl.getShaderInfoLog(shader);
      gl.deleteShader(shader);
      throw new Error('An error occurred compiling the shaders: ' + info);
    }
    return shader;
  }

  private initBuffers() {
    const gl = this.gl;

    this.positionBuffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.positionBuffer);
    const positions = [-1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0, 1.0];
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(positions), gl.STATIC_DRAW);

    this.texCoordBuffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.texCoordBuffer);
    const texCoords = [0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0];
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(texCoords), gl.STATIC_DRAW);
  }

  private initTexture() {
    const gl = this.gl;
    this.texture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

    this.matteTexture = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, this.matteTexture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    // 1×1 opaque matte so the sampler stays complete before a matte video loads.
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      gl.RGBA,
      1,
      1,
      0,
      gl.RGBA,
      gl.UNSIGNED_BYTE,
      new Uint8Array([255, 255, 255, 255]),
    );
  }

  private isSourceReady(
    source: HTMLVideoElement | VideoFrame | HTMLImageElement | HTMLCanvasElement,
  ): boolean {
    if (!source) return false;

    // Solid-color/backdrop canvases (1×1 tiles) are valid texture sources.
    if (typeof HTMLCanvasElement !== 'undefined' && source instanceof HTMLCanvasElement) {
      return source.width > 0 && source.height > 0;
    }

    if (typeof VideoFrame !== 'undefined' && source instanceof VideoFrame) {
      try {
        return source.codedWidth > 0;
      } catch {
        return false;
      }
    }

    if (typeof source === 'object' && 'naturalWidth' in source) {
      const img = source as HTMLImageElement;
      return img.complete && img.naturalWidth > 0;
    }

    if (typeof source === 'object' && 'readyState' in source) {
      const video = source as HTMLVideoElement;
      return (
        video.readyState >= 2 &&
        !!video.src &&
        !video.src.endsWith('?path=') &&
        !video.src.endsWith('?path=undefined')
      );
    }

    return false;
  }

  public render(
    source: HTMLVideoElement | VideoFrame | HTMLImageElement | HTMLCanvasElement,
    effects: ClipEffects,
    transform: ClipTransform,
    canvasWidth: number,
    canvasHeight: number,
    chromaKey?: ChromaKeySettings,
    skipTextureUpload = false,
    matteSource?: HTMLVideoElement | VideoFrame | HTMLImageElement | HTMLCanvasElement | null,
    fitMode: 'fit' | 'fill' = 'fill',
  ) {
    if (!this.isSourceReady(source)) {
      return;
    }

    const gl = this.gl;

    gl.viewport(0, 0, canvasWidth, canvasHeight);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

    gl.useProgram(this.program);

    const posLocation = gl.getAttribLocation(this.program, 'a_position');
    gl.enableVertexAttribArray(posLocation);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.positionBuffer);
    gl.vertexAttribPointer(posLocation, 2, gl.FLOAT, false, 0, 0);

    const texLocation = gl.getAttribLocation(this.program, 'a_texCoord');
    gl.enableVertexAttribArray(texLocation);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.texCoordBuffer);
    gl.vertexAttribPointer(texLocation, 2, gl.FLOAT, false, 0, 0);

    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.texture);
    gl.uniform1i(this.u['u_image'], 0);
    if (!skipTextureUpload) {
      try {
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
      } catch {
        return;
      }
    }

    // Matte plane (unit 1) — luma matte multiplied into alpha in the shader.
    let matteReady = false;
    if (matteSource && this.isSourceReady(matteSource)) {
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, this.matteTexture);
      try {
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, matteSource);
        matteReady = true;
      } catch {
        matteReady = false;
      }
      gl.activeTexture(gl.TEXTURE0);
    }
    gl.uniform1i(this.u['u_matte'], 1);
    gl.uniform1f(this.u['u_hasMatte'], matteReady ? 1.0 : 0.0);

    gl.uniform1f(this.u['u_brightness'], effects.brightness);
    gl.uniform1f(this.u['u_contrast'], effects.contrast);
    gl.uniform1f(this.u['u_saturation'], effects.saturation);
    gl.uniform1f(this.u['u_temperature'], effects.temperature);
    gl.uniform1f(this.u['u_highlights'], effects.highlights);
    gl.uniform1f(this.u['u_shadows'], effects.shadows);
    gl.uniform1f(this.u['u_vignette'], effects.vignette);
    gl.uniform1f(this.u['u_opacity'], transform.opacity);

    // Chroma Key
    const keyEnabled = chromaKey?.enabled ? 1.0 : 0.0;
    const keyColor = chromaKey?.keyColor ?? [0.0, 1.0, 0.0];
    const similarity = chromaKey?.similarity ?? 0.4;
    const smoothness = chromaKey?.smoothness ?? 0.1;

    gl.uniform1f(this.u['u_chromaKeyEnabled'], keyEnabled);
    gl.uniform3fv(this.u['u_chromaKeyColor'], keyColor);
    gl.uniform1f(this.u['u_chromaSimilarity'], similarity);
    gl.uniform1f(this.u['u_chromaSmoothness'], smoothness);

    const matrix = this.buildTransformMatrix(
      transform,
      canvasWidth,
      canvasHeight,
      sourceAspectOf(source),
      fitMode,
    );
    gl.uniformMatrix3fv(this.u['u_matrix'], false, matrix);

    gl.drawArrays(gl.TRIANGLES, 0, 6);
  }

  public clear() {
    const gl = this.gl;
    gl.clearColor(0.0, 0.0, 0.0, 1.0);
    gl.clear(gl.COLOR_BUFFER_BIT);
  }

  private buildTransformMatrix(
    transform: ClipTransform,
    width: number,
    height: number,
    sourceAspect?: number,
    fitMode: 'fit' | 'fill' = 'fill',
  ): Float32Array {
    const tx = (2.0 * transform.x) / width;
    const ty = (-2.0 * transform.y) / height;

    const angleRad = (transform.rotation * Math.PI) / 180.0;
    const c = Math.cos(angleRad);
    const s = Math.sin(angleRad);

    // Aspect handling: the quad maps the full texture to NDC, so scale the
    // quad (not the UVs) to preserve the source aspect ratio. 'fit'
    // letterboxes/pillarboxes; 'fill' scales up and crops the overflow.
    // Solid 1x1 backdrop canvases must pass fitMode 'fill' to cover.
    const fit = computeFitScale(sourceAspect, width, height, fitMode);

    const sx = transform.scaleX * fit.x;
    const sy = transform.scaleY * fit.y;

    // ponytail: write into pre-allocated scratch — zero alloc per frame
    const m = this.scratchMatrix;
    m[0] = sx * c;
    m[1] = sx * s;
    m[2] = 0;
    m[3] = -sy * s;
    m[4] = sy * c;
    m[5] = 0;
    m[6] = tx;
    m[7] = ty;
    m[8] = 1;
    return m;
  }

  public destroy() {
    const gl = this.gl;
    if (this.positionBuffer) gl.deleteBuffer(this.positionBuffer);
    if (this.texCoordBuffer) gl.deleteBuffer(this.texCoordBuffer);
    if (this.texture) gl.deleteTexture(this.texture);
    if (this.matteTexture) gl.deleteTexture(this.matteTexture);
    if (this.program) gl.deleteProgram(this.program);
  }
}
