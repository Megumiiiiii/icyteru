import * as THREE from 'three'
import { FBXLoader } from 'three/examples/jsm/loaders/FBXLoader.js'
import type { VRM, VRMHumanBoneName } from '@pixiv/three-vrm'

/** Standard Mixamo rig -> VRM Humanoid bone map (official Pixiv three-vrm mapping). */
const MIXAMO_VRM_RIG_MAP: Record<string, VRMHumanBoneName> = {
  mixamorigHips: 'hips',
  mixamorigSpine: 'spine',
  mixamorigSpine1: 'chest',
  mixamorigSpine2: 'upperChest',
  mixamorigNeck: 'neck',
  mixamorigHead: 'head',
  mixamorigLeftShoulder: 'leftShoulder',
  mixamorigLeftArm: 'leftUpperArm',
  mixamorigLeftForeArm: 'leftLowerArm',
  mixamorigLeftHand: 'leftHand',
  mixamorigLeftHandThumb1: 'leftThumbMetacarpal',
  mixamorigLeftHandThumb2: 'leftThumbProximal',
  mixamorigLeftHandThumb3: 'leftThumbDistal',
  mixamorigLeftHandIndex1: 'leftIndexProximal',
  mixamorigLeftHandIndex2: 'leftIndexIntermediate',
  mixamorigLeftHandIndex3: 'leftIndexDistal',
  mixamorigLeftHandMiddle1: 'leftMiddleProximal',
  mixamorigLeftHandMiddle2: 'leftMiddleIntermediate',
  mixamorigLeftHandMiddle3: 'leftMiddleDistal',
  mixamorigLeftHandRing1: 'leftRingProximal',
  mixamorigLeftHandRing2: 'leftRingIntermediate',
  mixamorigLeftHandRing3: 'leftRingDistal',
  mixamorigLeftHandPinky1: 'leftLittleProximal',
  mixamorigLeftHandPinky2: 'leftLittleIntermediate',
  mixamorigLeftHandPinky3: 'leftLittleDistal',
  mixamorigRightShoulder: 'rightShoulder',
  mixamorigRightArm: 'rightUpperArm',
  mixamorigRightForeArm: 'rightLowerArm',
  mixamorigRightHand: 'rightHand',
  mixamorigRightHandThumb1: 'rightThumbMetacarpal',
  mixamorigRightHandThumb2: 'rightThumbProximal',
  mixamorigRightHandThumb3: 'rightThumbDistal',
  mixamorigRightHandIndex1: 'rightIndexProximal',
  mixamorigRightHandIndex2: 'rightIndexIntermediate',
  mixamorigRightHandIndex3: 'rightIndexDistal',
  mixamorigRightHandMiddle1: 'rightMiddleProximal',
  mixamorigRightHandMiddle2: 'rightMiddleIntermediate',
  mixamorigRightHandMiddle3: 'rightMiddleDistal',
  mixamorigRightHandRing1: 'rightRingProximal',
  mixamorigRightHandRing2: 'rightRingIntermediate',
  mixamorigRightHandRing3: 'rightRingDistal',
  mixamorigRightHandPinky1: 'rightLittleProximal',
  mixamorigRightHandPinky2: 'rightLittleIntermediate',
  mixamorigRightHandPinky3: 'rightLittleDistal',
  mixamorigLeftUpLeg: 'leftUpperLeg',
  mixamorigLeftLeg: 'leftLowerLeg',
  mixamorigLeftFoot: 'leftFoot',
  mixamorigLeftToeBase: 'leftToes',
  mixamorigRightUpLeg: 'rightUpperLeg',
  mixamorigRightLeg: 'rightLowerLeg',
  mixamorigRightFoot: 'rightFoot',
  mixamorigRightToeBase: 'rightToes',
}

function normalizeMixamoName(raw: string): string {
  // Strip Mixamo namespace variants like "mixamorig1:Hips" or "mixamorig:Hips"
  return raw.replace(/^mixamorig\d*:/i, 'mixamorig')
}

export function retargetMixamoBuffer(buffer: ArrayBuffer, vrm: VRM, clipName: string): THREE.AnimationClip | null {
  const loader = new FBXLoader()
  const asset = loader.parse(buffer, '')
  const clip = THREE.AnimationClip.findByName(asset.animations, 'mixamo.com') ?? asset.animations[0]
  if (!clip) return null

  const tracks: THREE.KeyframeTrack[] = []
  const restRotationInverse = new THREE.Quaternion()
  const parentRestWorldRotation = new THREE.Quaternion()
  const quatA = new THREE.Quaternion()
  const vec3 = new THREE.Vector3()

  // Compute hips height scale between Mixamo rig and VRM rig
  const motionHipsNode = asset.getObjectByName('mixamorigHips')
    ?? asset.children.find(c => /hips/i.test(c.name))
  const motionHipsHeight = motionHipsNode ? Math.abs(motionHipsNode.position.y) || 100 : 100

  const vrmHipsY = vrm.humanoid?.getNormalizedBoneNode('hips')?.getWorldPosition(vec3).y ?? 1
  const vrmRootY = vrm.scene.getWorldPosition(vec3).y
  const vrmHipsHeight = Math.abs(vrmHipsY - vrmRootY) || 0.85
  const hipsPositionScale = vrmHipsHeight / motionHipsHeight

  const isVrm0 = vrm.meta?.metaVersion === '0'

  for (const track of clip.tracks) {
    const [rawRigName, propertyName] = track.name.split('.')
    if (!rawRigName || !propertyName) continue
    const vrmBoneName = MIXAMO_VRM_RIG_MAP[normalizeMixamoName(rawRigName)]
    if (!vrmBoneName) continue

    const vrmNode = vrm.humanoid?.getNormalizedBoneNode(vrmBoneName)
    if (!vrmNode) continue
    const vrmNodeName = vrmNode.name

    const mixamoRigNode = asset.getObjectByName(rawRigName)
    if (!mixamoRigNode) continue

    if (track instanceof THREE.QuaternionKeyframeTrack) {
      mixamoRigNode.getWorldQuaternion(restRotationInverse).invert()
      if (mixamoRigNode.parent) {
        mixamoRigNode.parent.getWorldQuaternion(parentRestWorldRotation)
      } else {
        parentRestWorldRotation.identity()
      }

      const values = Float32Array.from(track.values)
      for (let i = 0; i < values.length; i += 4) {
        quatA.fromArray(values, i)
        quatA.premultiply(parentRestWorldRotation).multiply(restRotationInverse)
        if (isVrm0) {
          quatA.x = -quatA.x
          quatA.z = -quatA.z
        }
        quatA.toArray(values, i)
      }

      tracks.push(new THREE.QuaternionKeyframeTrack(`${vrmNodeName}.${propertyName}`, track.times, values))
    } else if (track instanceof THREE.VectorKeyframeTrack && vrmBoneName === 'hips' && propertyName === 'position') {
      // Keep X & Z centered at 0 so 360° spins and walks stay inside the overlay canvas,
      // while preserving vertical bounce/jump on Y!
      const values = Float32Array.from(track.values)
      for (let i = 0; i < values.length; i += 3) {
        values[i] = 0
        values[i + 1] = values[i + 1] * hipsPositionScale
        values[i + 2] = 0
      }
      tracks.push(new THREE.VectorKeyframeTrack(`${vrmNodeName}.${propertyName}`, track.times, values))
    }
  }

  if (tracks.length === 0) return null
  return new THREE.AnimationClip(clipName, clip.duration, tracks)
}
