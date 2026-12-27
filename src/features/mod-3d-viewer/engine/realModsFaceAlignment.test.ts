import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import * as THREE from 'three';
import { decodeIndexBuffer, decodeVertexBuffer } from './bufferDecoder';
import { placeFaceMeshes } from './facePlacement';
import { extractFbxFaceSource } from './fbxFaceExtractor';
import { computeCanonicalAabb, estimateAnatomicalNeckAnchor } from './meshMath';
import { createMotionController } from './motionController';
import type { ParsedMeshInput } from './webGpuEngineTypes';

const GIMI_ROOT = String.raw`E:\Data\XXMI Launcher\GIMI\Mods`;
const APPDATA_BASE = path.join(
  process.env.APPDATA ?? '',
  'com.reynalivan.emmm.dev',
  'mod3d-base-assets',
  'gimi',
);

const HAS_LOCAL_FIXTURES = fs.existsSync(GIMI_ROOT) && fs.existsSync(APPDATA_BASE);

function loadRealPositionMesh(posFilePath: string): ParsedMeshInput {
  const bytes = new Uint8Array(fs.readFileSync(posFilePath));
  const vb = decodeVertexBuffer(bytes, 40);
  if (!vb) throw new Error(`Failed decoding ${posFilePath}`);
  return {
    id: path.basename(posFilePath),
    label: path.basename(posFilePath),
    positions: vb.positions,
    normals: vb.normals,
    uvs: null,
    indices: new Uint32Array([0, 1, 2]),
  };
}

/**
 * Estimates the mod's actual head/face anatomical vertical band using the body's
 * torso-to-neck pinch rather than raw `maxY` (which gets skewed by tall bunny ears/hats).
 */
function estimateModNeckAndHeadCenter(mesh: ParsedMeshInput) {
  const bounds = computeCanonicalAabb([mesh], 'y')!;
  const pts: Array<[number, number, number]> = [];
  const vCount = Math.floor(mesh.positions.length / 3);
  const step = Math.max(1, Math.floor(vCount / 6000));
  for (let i = 0; i < vCount; i += step) {
    pts.push([mesh.positions[i * 3]!, mesh.positions[i * 3 + 1]!, mesh.positions[i * 3 + 2]!]);
  }
  const anchor = estimateAnatomicalNeckAnchor(pts, bounds);
  return {
    minY: bounds.minY,
    maxY: bounds.maxY,
    neckY: anchor?.neckY ?? bounds.minY + Math.min(bounds.height, 1.8) * 0.82,
  };
}

const describeLocal = HAS_LOCAL_FIXTURES ? describe : describe.skip;

describeLocal('Real-mod FBX Face Alignment Audit (local GIMI fixtures)', () => {
  const cases = [
    {
      label:
        'Arlecchino (tall bunny ears) with Amber fallback FBX (mismatched archetype stress test)',
      posPath: path.join(
        GIMI_ROOT,
        String.raw`Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle\Abracadabra Arlecchino Thicc Bunny Ears\ArlecchinoPosition.buf`,
      ),
      fbxPath: path.join(APPDATA_BASE, String.raw`Amber\Avatar_Girl_Bow_Ambor.fbx`),
      diffuseRelPath: 'cachedbaseasset::gimi/Arlecchino/ArlecchinoFaceHeadDiffuse.dds',
      characterName: 'Arlecchino',
    },
    {
      label: 'Arlecchino (tall bunny ears) with Eula Lady template FBX',
      posPath: path.join(
        GIMI_ROOT,
        String.raw`Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle\Abracadabra Arlecchino Thicc Bunny Ears\ArlecchinoPosition.buf`,
      ),
      fbxPath: path.join(APPDATA_BASE, String.raw`Eula\NPC_Avatar_Lady_Claymore_Eula (merge).fbx`),
      diffuseRelPath: 'cachedbaseasset::gimi/Arlecchino/ArlecchinoFaceHeadDiffuse.dds',
      characterName: 'Arlecchino',
    },
    {
      label: 'Chiori (girl) with Ganyu Girl template FBX',
      posPath: path.join(
        GIMI_ROOT,
        String.raw`Chiori\Chiori-BottomHeavy(NSFW)\0Default\ChioriPosition.buf`,
      ),
      fbxPath: path.join(APPDATA_BASE, String.raw`Ganyu\Avatar_Girl_Bow_Ganyu (merge).fbx`),
      diffuseRelPath: 'cachedbaseasset::gimi/Chiori/ChioriFaceHeadDiffuse.dds',
      characterName: 'Chiori',
    },
    {
      label: 'AmberBunnyGirl (bunny ears) with Amber FBX',
      posPath: path.join(GIMI_ROOT, String.raw`Amber\AmberBunnyGirl v1.3\AmberPosition.buf`),
      fbxPath: path.join(APPDATA_BASE, String.raw`Amber\Avatar_Girl_Bow_Ambor.fbx`),
      diffuseRelPath: 'AmberFaceHeadDiffuse.dds',
      characterName: 'Amber',
    },
    {
      label: 'Clorinde with Clorinde FBX',
      posPath: path.join(
        GIMI_ROOT,
        String.raw`Clorinde\ClorindeSummerSwimsuitP\ClorindeMod-10\ClorindePosition.buf`,
      ),
      fbxPath: path.join(APPDATA_BASE, String.raw`Clorinde\NPC_Avatar_Lady_Sword_Clorinde.fbx`),
      diffuseRelPath:
        'cachedbaseasset::gimi/Clorinde/Avatar_Lady_Sword_Clorinde_Tex_Face_Diffuse.png',
      characterName: 'Clorinde',
    },
    {
      label: 'Skirk (Girl rig) with Skirk FBX',
      posPath: path.join(GIMI_ROOT, String.raw`Skirk\SkirkBodyPosition.buf`),
      fbxPath: path.join(APPDATA_BASE, String.raw`Skirk\NPC_Avatar_Girl_Undefined_Skirk.fbx`),
      diffuseRelPath: 'cachedbaseasset::gimi/Skirk/SkirkFaceHeadDiffuse.dds',
      characterName: 'Skirk',
    },
  ];

  for (const c of cases) {
    it(`aligns face accurately onto head cavity via skeleton-first FacePlacer: ${c.label}`, async () => {
      if (!fs.existsSync(c.posPath) || !fs.existsSync(c.fbxPath)) return;
      const modMesh = loadRealPositionMesh(c.posPath);
      const fbxBytes = new Uint8Array(fs.readFileSync(c.fbxPath));
      const faceSource = await extractFbxFaceSource(
        fbxBytes,
        'blob:test',
        c.characterName,
        c.diffuseRelPath,
      );
      expect(faceSource).not.toBeNull();
      expect(faceSource!.rigAnchor.hasSkeletonBones).toBe(true);
      const placed = placeFaceMeshes(faceSource!, null, [modMesh], 'y', THREE);
      expect(placed.meshes.length).toBeGreaterThan(0);

      const faceBounds = placed.placedFaceBounds;
      const { neckY, minY, maxY } = estimateModNeckAndHeadCenter(modMesh);
      const faceCenterY = (faceBounds.minY + faceBounds.maxY) * 0.5;
      const faceCenterX = (faceBounds.minX + faceBounds.maxX) * 0.5;

      // Face chin (faceBounds.minY) must sit near/just above the neck (neckY - 0.04m .. neckY + 0.08m),
      // and face center must sit 0.04m .. 0.16m above neck (never sunken in chest or floating in ears!).
      const chinAboveNeck = faceBounds.minY - neckY;
      const centerAboveNeck = faceCenterY - neckY;
      console.log(
        `[FBX-ALIGN-V6] ${c.label}: modY=[${minY.toFixed(3)},${maxY.toFixed(3)}] fbxBoneNeckY=${faceSource!.rigAnchor.neckPos[1].toFixed(3)} neckY=${neckY.toFixed(3)} faceY=[${faceBounds.minY.toFixed(3)},${faceBounds.maxY.toFixed(3)}] faceX=${faceCenterX.toFixed(3)} chin-neck=${chinAboveNeck.toFixed(3)} center-neck=${centerAboveNeck.toFixed(3)}`,
      );
      expect(Math.abs(faceCenterX)).toBeLessThan(0.035);
      expect(chinAboveNeck).toBeGreaterThan(-0.045);
      expect(chinAboveNeck).toBeLessThan(0.085);
      expect(centerAboveNeck).toBeGreaterThan(0.035);
      expect(centerAboveNeck).toBeLessThan(0.165);
    }, 20_000);
  }

  const idleRealMods = [
    {
      name: 'GIMI AmberBunnyGirl',
      posPath: path.join(GIMI_ROOT, String.raw`Amber\AmberBunnyGirl v1.3\AmberPosition.buf`),
      ibPaths: [
        path.join(GIMI_ROOT, String.raw`Amber\AmberBunnyGirl v1.3\AmberBody.ib`),
        path.join(GIMI_ROOT, String.raw`Amber\AmberBunnyGirl v1.3\AmberHead.ib`),
      ],
      upAxis: 'y' as const,
    },
    {
      name: 'GIMI Chiori (BottomHeavy)',
      posPath: path.join(
        GIMI_ROOT,
        String.raw`Chiori\Chiori-BottomHeavy(NSFW)\0Default\ChioriPosition.buf`,
      ),
      ibPaths: [
        path.join(GIMI_ROOT, String.raw`Chiori\Chiori-BottomHeavy(NSFW)\0Default\ChioriBody.ib`),
        path.join(GIMI_ROOT, String.raw`Chiori\Chiori-BottomHeavy(NSFW)\0Default\ChioriDress.ib`),
        path.join(GIMI_ROOT, String.raw`Chiori\Chiori-BottomHeavy(NSFW)\0Default\ChioriExtra.ib`),
        path.join(GIMI_ROOT, String.raw`Chiori\Chiori-BottomHeavy(NSFW)\0Default\ChioriHead.ib`),
      ],
      upAxis: 'y' as const,
    },
    {
      name: 'GIMI Clorinde',
      posPath: path.join(
        GIMI_ROOT,
        String.raw`Clorinde\ClorindeSummerSwimsuitP\ClorindeMod-10\ClorindePosition.buf`,
      ),
      ibPaths: [
        path.join(
          GIMI_ROOT,
          String.raw`Clorinde\ClorindeSummerSwimsuitP\ClorindeMod-10\ClorindeBody.ib`,
        ),
        path.join(
          GIMI_ROOT,
          String.raw`Clorinde\ClorindeSummerSwimsuitP\ClorindeMod-10\ClorindeDress.ib`,
        ),
      ],
      upAxis: 'y' as const,
    },
    {
      name: 'GIMI Arlecchino (Bunny Ears)',
      posPath: path.join(
        GIMI_ROOT,
        String.raw`Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle\Abracadabra Arlecchino Thicc Bunny Ears\ArlecchinoPosition.buf`,
      ),
      ibPaths: [
        path.join(
          GIMI_ROOT,
          String.raw`Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle\Abracadabra Arlecchino Thicc Bunny Ears\ArlecchinoBody.ib`,
        ),
        path.join(
          GIMI_ROOT,
          String.raw`Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle\Abracadabra Arlecchino Thicc Bunny Ears\ArlecchinoDress.ib`,
        ),
        path.join(
          GIMI_ROOT,
          String.raw`Arlecchino\DISABLED Abracadabra Arlecchino Thicc Toggle\Abracadabra Arlecchino Thicc Bunny Ears\ArlecchinoHead.ib`,
        ),
      ],
      upAxis: 'y' as const,
    },
    {
      name: 'SRMI Acheron',
      posPath: String.raw`E:\Data\XXMI Launcher\SRMI\Mods\archeron\DISABLED SkimpierAcheron3\AcheronBodyPosition.buf`,
      ibPaths: [
        String.raw`E:\Data\XXMI Launcher\SRMI\Mods\archeron\DISABLED SkimpierAcheron3\AcheronBodyA.ib`,
        String.raw`E:\Data\XXMI Launcher\SRMI\Mods\archeron\DISABLED SkimpierAcheron3\AcheronBodyB.ib`,
      ],
      upAxis: 'y' as const,
    },
    {
      name: 'ZZMI Anby (With Skirt, Z-up)',
      posPath: String.raw`E:\Data\XXMI Launcher\ZZMI\Mods\SkinSelectImpact\Anby\Anby Burger Booty\1 Anby with Skirt\AnbyBodyPosition.buf`,
      ibPaths: [
        String.raw`E:\Data\XXMI Launcher\ZZMI\Mods\SkinSelectImpact\Anby\Anby Burger Booty\1 Anby with Skirt\AnbyBodyA.ib`,
        String.raw`E:\Data\XXMI Launcher\ZZMI\Mods\SkinSelectImpact\Anby\Anby Burger Booty\1 Anby with Skirt\AnbyBodyB.ib`,
      ],
      upAxis: 'z' as const,
    },
  ];

  for (const c of idleRealMods) {
    it(`relaxes arms naturally with zero torso/hip dent & smooth triangles: ${c.name}`, () => {
      if (!fs.existsSync(c.posPath)) return;
      const modMesh = loadRealPositionMesh(c.posPath);
      const validIbs = c.ibPaths.filter((p) => fs.existsSync(p));
      const allIndices: number[] = [];
      const vCount = Math.floor(modMesh.positions.length / 3);
      for (const ibPath of validIbs) {
        const rawIb = new Uint8Array(fs.readFileSync(ibPath));
        const idx =
          decodeIndexBuffer(rawIb, 'DXGI_FORMAT_R32_UINT', 0, null, 0, vCount) ??
          decodeIndexBuffer(rawIb, 'DXGI_FORMAT_R16_UINT', 0, null, 0, vCount);
        if (!idx) continue;
        for (let k = 0; k + 2 < idx.length; k += 3) {
          allIndices.push(idx[k]!, idx[k + 1]!, idx[k + 2]!);
        }
      }

      const geo = new THREE.BufferGeometry();
      geo.setAttribute(
        'position',
        new THREE.BufferAttribute(new Float32Array(modMesh.positions), 3),
      );
      if (allIndices.length >= 3) {
        geo.setIndex(new THREE.BufferAttribute(new Uint32Array(allIndices), 1));
      }

      const ctrl = createMotionController();
      ctrl.attachMeshes([{ id: c.name, geo, isFace: false, upAxis: c.upAxis }]);
      const bounds = ctrl.getBounds()!;
      const toCan = (i: number, arr: Float32Array): [number, number, number] => {
        const ox = arr[i * 3]!;
        const oy = arr[i * 3 + 1]!;
        const oz = arr[i * 3 + 2]!;
        return c.upAxis === 'z' ? [ox, oz, -oy] : [ox, oy, oz];
      };

      // Find right-most wrist/hand vertex in arm band before idle.
      let handIdx = -1;
      let maxHandX = -Infinity;
      for (let i = 0; i < vCount; i += 1) {
        const [x, y, z] = toCan(i, modMesh.positions);
        const yn = (y - bounds.minY) / bounds.anatHeight;
        if (yn > 0.38 && yn < 0.72 && Math.abs(z - bounds.centerZ) < 0.15 && x > maxHandX) {
          maxHandX = x;
          handIdx = i;
        }
      }
      expect(handIdx).toBeGreaterThanOrEqual(0);
      const [beforeX, beforeY, beforeZ] = toCan(handIdx, modMesh.positions);

      ctrl.setAnimationMode('idle');
      const t0 = performance.now();
      for (let s = 0; s < 20; s += 1) ctrl.step(0.03);
      const stepMs = (performance.now() - t0) / 20;

      const pos = geo.getAttribute('position').array as Float32Array;
      const [afterX, afterY, afterZ] = toCan(handIdx, pos);

      // Measure P01..P99 edge-length distortion across real triangles (detects pinching / "penyok").
      const ratios: number[] = [];
      const edgeStep = Math.max(3, Math.floor(allIndices.length / 18000) * 3);
      for (let t = 0; t + 2 < allIndices.length; t += edgeStep) {
        const pairs: Array<[number, number]> = [
          [allIndices[t]!, allIndices[t + 1]!],
          [allIndices[t + 1]!, allIndices[t + 2]!],
          [allIndices[t + 2]!, allIndices[t]!],
        ];
        for (const [a, b] of pairs) {
          const d0 = Math.hypot(
            modMesh.positions[a * 3]! - modMesh.positions[b * 3]!,
            modMesh.positions[a * 3 + 1]! - modMesh.positions[b * 3 + 1]!,
            modMesh.positions[a * 3 + 2]! - modMesh.positions[b * 3 + 2]!,
          );
          if (d0 < 0.002) continue;
          const d1 = Math.hypot(
            pos[a * 3]! - pos[b * 3]!,
            pos[a * 3 + 1]! - pos[b * 3 + 1]!,
            pos[a * 3 + 2]! - pos[b * 3 + 2]!,
          );
          ratios.push(d1 / d0);
        }
      }
      ratios.sort((a, b) => a - b);
      const p01 = ratios[Math.floor(ratios.length * 0.01)] ?? 1;
      const p99 = ratios[Math.floor(ratios.length * 0.99)] ?? 1;

      const dropDegR = (bounds.rightArm.shoulderDropAngle * 180) / Math.PI;
      const elbowDegR = (bounds.rightArm.elbowInwardAngle * 180) / Math.PI;
      console.log(
        `[IDLE-GLOBAL] ${c.name}: anatH=${bounds.anatHeight.toFixed(3)} hipW=${bounds.hipHalfWidth.toFixed(3)} shDeg=${dropDegR.toFixed(1)} elIn=${elbowDegR.toFixed(1)} hand (${beforeX.toFixed(3)},${beforeY.toFixed(3)},${beforeZ.toFixed(3)}) -> (${afterX.toFixed(3)},${afterY.toFixed(3)},${afterZ.toFixed(3)}) edgeP01..P99=[${p01.toFixed(3)}..${p99.toFixed(3)}] step=${stepMs.toFixed(2)}ms`,
      );

      // Hand moves noticeably closer to hip and lower, without clipping inside hipHalfWidth.
      expect(afterX).toBeLessThan(beforeX - 0.07);
      expect(afterX).toBeGreaterThan(bounds.centerX + bounds.hipHalfWidth - 0.015);
      expect(afterY).toBeLessThan(beforeY - 0.02);
      expect(afterZ).toBeGreaterThan(beforeZ + 0.015);
      // Edge-stretch P01..P99 stays smooth (allowing natural inner-knuckle curl flexion on fingers).
      expect(p01).toBeGreaterThan(0.84);
      expect(p99).toBeLessThan(1.14);
    });
  }
});
