'use strict';
(function () {
  // ============================================================
  // 姿态模式 · Blender 式控制器示例（2D 交互原型）
  // 仅用于确认「显示形态 + 操作方式」，非最终 3D 实现。
  // ============================================================
  var ASSET = 'controller-example-assets/';
  var BG = '#13161b';
  var C = { amber: '#ffbe37', blue: '#41cdff', pink: '#ff699b', sel: '#ff9a3d', x: '#ff5f56', y: '#6fd35f', z: '#4f8ff7' };
  var FS = 0.9; // 面部画布内 1024 图像缩放系数（上对齐，下方留给下颌控制器）
  var JAW_MAX = 46, LID_MAX = 55, GAZE_MAX = 26, BROW_UP_MAX = 42, BROW_DOWN_MAX = 34;

  function $(s, el) { return (el || document).querySelector(s); }
  function clamp(v, a, b) { return Math.max(a, Math.min(b, v)); }
  function rad(d) { return d * Math.PI / 180; }
  function deg(r) { return r * 180 / Math.PI; }
  function normDeg(d) { d = ((d + 180) % 360 + 360) % 360 - 180; return d; }
  function n2(v) { return Math.round(v * 100) / 100; }
  function f3(v) { return Math.round(v * 1000) / 1000; }
  function rgba(hex, a) {
    var n = parseInt(hex.slice(1), 16);
    return 'rgba(' + ((n >> 16) & 255) + ',' + ((n >> 8) & 255) + ',' + (n & 255) + ',' + a + ')';
  }
  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'); }
  function fmtSigned(v, n) { return (v >= 0 ? '+' : '') + v.toFixed(n); }
  function fmtDeg(v) { return fmtSigned(v, 1) + '°'; }
  function fmtDeg0(v) { return fmtSigned(v, 0) + '°'; }
  function fmtDeg1(v) { return fmtSigned(v, 1) + '°'; }

  // ---------------- 2D affine matrix ----------------
  // [a,b,c,d,e,f] : x' = a*x + c*y + e ; y' = b*x + d*y + f
  var Mat = {
    mul: function (m, n) {
      return [
        m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]
      ];
    },
    tr: function (tx, ty) { return [1, 0, 0, 1, tx, ty]; },
    rot: function (r) { var c = Math.cos(r), s = Math.sin(r); return [c, s, -s, c, 0, 0]; },
    rotAround: function (r, px, py) { return Mat.mul(Mat.tr(px, py), Mat.mul(Mat.rot(r), Mat.tr(-px, -py))); },
    scaleAround: function (s, px, py) { return Mat.mul(Mat.tr(px, py), Mat.mul([s, 0, 0, s, 0, 0], Mat.tr(-px, -py))); },
    pt: function (m, x, y) { return [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]; }
  };

  // ---------------- 人台几何（640 视口坐标） ----------------
  var G = {
    rootPivot: [320, 622], cogPivot: [320, 262],
    pSpine1: [320, 224], pSpine2: [320, 204], pChest: [320, 188],
    headC: [320, 86],
    // 画面左 = 角色右（粉，后缀 _R）
    shR: [264, 150], elR: [206, 155], wrR: [160, 155], tipR: [143, 155],
    // 画面右 = 角色左（蓝，后缀 _L）
    shL: [376, 150], elL: [434, 155], wrL: [480, 155], tipL: [497, 155],
    hipR: [292, 312], knR: [289, 418], anR: [284, 512], toeR: [280, 612],
    hipL: [345, 312], knL: [348, 418], anL: [356, 512], toeL: [362, 612],
    footIconR: [280, 568], footIconL: [359, 568],
    poleArmR: [206, 174], poleArmL: [434, 174],
    poleLegR: [265, 418], poleLegL: [372, 418]
  };

  // ---------------- 控制器注册表 ----------------
  var CONTROLLERS = [
    { id: 'body.root', view: 'body', group: '人体', name: 'root', color: C.amber, kind: 'root', keys: ['G', 'R', 'S'], map: 'root（世界原点）', tip: '整体位移 / 旋转 / 缩放；拖地面圆环移动，R 旋转，S 缩放。' },
    { id: 'body.cog', view: 'body', group: '人体', name: '骨盆 · COG', color: C.amber, kind: 'move', keys: ['G', 'R'], map: 'pelvis（重心，联动全身）', tip: '重心平移与整体旋转；腿由脚 IK 自动跟随。' },
    { id: 'body.spine1', view: 'body', group: '人体', name: '腰 · spine_01', color: C.amber, kind: 'rotate', keys: ['R'], map: 'spine_01', tip: '腰 / 上身弯曲旋转；手臂与头随动。' },
    { id: 'body.spine2', view: 'body', group: '人体', name: '背 · spine_02', color: C.amber, kind: 'rotate', keys: ['R'], map: 'spine_02', tip: '背部弯曲；手臂与头随动。' },
    { id: 'body.chest', view: 'body', group: '人体', name: '胸 · chest', color: C.amber, kind: 'rotate', keys: ['R'], map: 'chest', tip: '胸廓旋转；手臂、头、头发随动。' },
    { id: 'body.head', view: 'body', group: '人体', name: '头 · head', color: C.amber, kind: 'rotate', keys: ['R'], map: 'head（含 neck）', tip: '头部转动；外圈环跟随朝向。' },
    { id: 'body.handR', view: 'body', group: '人体', name: '手 IK · 右', color: C.pink, kind: 'ik-hand', keys: ['G', 'R'], map: 'hand_r ← upper_arm_r → forearm_r', tip: '拖动 = 手腕 IK 目标，肘部自动解算；选中时显示肘极向标记。R = 手掌朝向（P1）。' },
    { id: 'body.handL', view: 'body', group: '人体', name: '手 IK · 左', color: C.blue, kind: 'ik-hand', keys: ['G', 'R'], map: 'hand_l ← upper_arm_l → forearm_l', tip: '拖动 = 手腕 IK 目标，肘部自动解算；选中时显示肘极向标记。R = 手掌朝向（P1）。' },
    { id: 'body.footR', view: 'body', group: '人体', name: '脚 IK · 右', color: C.pink, kind: 'ik-foot', keys: ['G', 'R'], map: 'foot_r ← thigh_r → shin_r', tip: '拖动 = 脚踝 IK 目标，膝盖自动弯曲；选中时显示膝极向标记。R = 脚掌俯仰。' },
    { id: 'body.footL', view: 'body', group: '人体', name: '脚 IK · 左', color: C.blue, kind: 'ik-foot', keys: ['G', 'R'], map: 'foot_l ← thigh_l → shin_l', tip: '拖动 = 脚踝 IK 目标，膝盖自动弯曲；选中时显示膝极向标记。R = 脚掌俯仰。' },
    { id: 'face.jaw', view: 'face', group: '面部', name: '下颌 · jaw', color: C.amber, kind: 'face-jaw', keys: ['G ↕'], map: 'jaw', tip: '上下拖动 = 张口 / 闭口；真实实现可直接驱动 jaw 骨（可联动 jawOpen 形态键）。' },
    { id: 'face.eyeL', view: 'face', group: '面部', name: '眼 · L', color: C.blue, kind: 'face-eye', keys: ['G / 拖'], map: 'eye_l', tip: '拖注视点 = 眼球偏航 / 俯仰；真实实现直接旋转 eye_l 骨。' },
    { id: 'face.eyeR', view: 'face', group: '面部', name: '眼 · R', color: C.pink, kind: 'face-eye', keys: ['G / 拖'], map: 'eye_r', tip: '拖注视点 = 眼球偏航 / 俯仰；真实实现直接旋转 eye_r 骨。' },
    { id: 'face.lidL', view: 'face', group: '面部', name: '上睑 · L', color: C.blue, kind: 'face-lid', keys: ['G ↓'], map: 'lid_upper_l', tip: '向下拖动 = 闭眼；示例用实测烘焙帧叠加显示。' },
    { id: 'face.lidR', view: 'face', group: '面部', name: '上睑 · R', color: C.pink, kind: 'face-lid', keys: ['G ↓'], map: 'lid_upper_r', tip: '向下拖动 = 闭眼；示例用实测烘焙帧叠加显示。' },
    { id: 'face.browL', view: 'face', group: '面部', name: '眉 · L', color: C.blue, kind: 'face-brow', keys: ['G ↕'], map: 'brow_l', tip: '向上拖 = 抬眉，向下拖 = 压眉。' },
    { id: 'face.browR', view: 'face', group: '面部', name: '眉 · R', color: C.pink, kind: 'face-brow', keys: ['G ↕'], map: 'brow_r', tip: '向上拖 = 抬眉，向下拖 = 压眉（示例右眉帧由左眉镜像）。' }
  ];
  var CTRL_BY_ID = {};
  CONTROLLERS.forEach(function (c) { CTRL_BY_ID[c.id] = c; });
  var BODY_IDS = CONTROLLERS.filter(function (c) { return c.view === 'body'; }).map(function (c) { return c.id; });

  // ---------------- 面部布局（1024 画布坐标 = 图像坐标 × FS） ----------------
  function fp(x, y) { return [x * FS, y * FS]; }
  var FACE = (function () {
    var eyeRc = fp(300, 622), eyeLc = fp(708, 622);
    var lidR = { p0: fp(204, 586), c: fp(300, 504), p2: fp(396, 586) };
    var lidL = { p0: fp(612, 586), c: fp(708, 504), p2: fp(804, 586) };
    var browR = { p0: fp(198, 500), c: fp(302, 424), p2: fp(412, 496) };
    var browL = { p0: fp(608, 498), c: fp(726, 424), p2: fp(846, 492) };
    function peakY(a) { return (a.p0[1] + 2 * a.c[1] + a.p2[1]) / 4; }
    return {
      eyeRc: eyeRc, eyeLc: eyeLc, lidR: lidR, lidL: lidL, browR: browR, browL: browL,
      jawRect: [396 * FS, 1028 * FS, 228 * FS, 54 * FS],
      peakYR: peakY(lidR), peakYL: peakY(lidL), peakBrowR: peakY(browR), peakBrowL: peakY(browL)
    };
  })();

  // ---------------- 状态 ----------------
  function defaultState() {
    return {
      view: 'body', selected: null, hover: null,
      showBones: false, showLabels: true,
      body: {
        root: { tx: 0, ty: 0, rot: 0, scale: 1 },
        cog: { tx: 0, ty: 0, rot: 0 },
        spine1: 0, spine2: 0, chest: 0, head: 0,
        handR: { x: 0, y: 0, rot: 0 }, handL: { x: 0, y: 0, rot: 0 },
        footR: { x: 0, y: 0, rot: 0 }, footL: { x: 0, y: 0, rot: 0 }
      },
      face: {
        jaw: 0, blinkL: 0, blinkR: 0,
        browL: { up: 0, down: 0 }, browR: { up: 0, down: 0 },
        gazeL: { x: 0, y: 0 }, gazeR: { x: 0, y: 0 }
      },
      modal: null, press: null, msg: null, msgTimer: null,
      lastMouse: { body: [320, 320], face: [512, 512] }
    };
  }
  var S = defaultState();
  var lastPose = null;

  // ---------------- DOM ----------------
  var stage, cvBody, cvFace, svgBody, svgFace, ctrlList, statusbar;
  var IM = {};
  var BODY_IMG = ['thigh_l', 'thigh_r', 'shin_l', 'shin_r', 'foot_l', 'foot_r', 'mid', 'upper', 'arm_upper_l', 'arm_upper_r', 'arm_fore_l', 'arm_fore_r', 'head'];
  var FACE_IMG = ['face_base', 'face_patch_jaw', 'face_patch_blink_l', 'face_patch_blink_r', 'face_patch_brow_l_up', 'face_patch_brow_l_down', 'face_patch_brow_r_up', 'face_patch_brow_r_down'];

  function faceBrowOffset(b) { return -b.up * BROW_UP_MAX + b.down * BROW_DOWN_MAX; }
  function setBrow(b, off) {
    if (off <= 0) { b.up = clamp(-off / BROW_UP_MAX, 0, 1); b.down = 0; }
    else { b.up = 0; b.down = clamp(off / BROW_DOWN_MAX, 0, 1); }
  }

  // ---------------- 2 骨解析 IK ----------------
  function solveIK(hip, kneeRest, ankleRest, target, pole) {
    var l1 = Math.hypot(kneeRest[0] - hip[0], kneeRest[1] - hip[1]);
    var l2 = Math.hypot(ankleRest[0] - kneeRest[0], ankleRest[1] - kneeRest[1]);
    var dx = target[0] - hip[0], dy = target[1] - hip[1];
    var d = Math.hypot(dx, dy);
    if (d < 1e-6) { dx = 0; dy = 1; d = 1; }
    var maxD = l1 + l2 - 0.8, minD = Math.abs(l1 - l2) + 0.8;
    var tc = [target[0], target[1]];
    var reach = 'ok';
    if (d > maxD) { tc = [hip[0] + dx / d * maxD, hip[1] + dy / d * maxD]; reach = 'max'; }
    else if (d < minD) { tc = [hip[0] + dx / d * minD, hip[1] + dy / d * minD]; reach = 'min'; }
    var a = Math.atan2(tc[1] - hip[1], tc[0] - hip[0]);
    var dd = Math.hypot(tc[0] - hip[0], tc[1] - hip[1]);
    var cosA = clamp((l1 * l1 + dd * dd - l2 * l2) / (2 * l1 * dd), -1, 1);
    var alpha = Math.acos(cosA);
    var k1 = [hip[0] + l1 * Math.cos(a + alpha), hip[1] + l1 * Math.sin(a + alpha)];
    var k2 = [hip[0] + l1 * Math.cos(a - alpha), hip[1] + l1 * Math.sin(a - alpha)];
    var knee = Math.hypot(k1[0] - pole[0], k1[1] - pole[1]) <= Math.hypot(k2[0] - pole[0], k2[1] - pole[1]) ? k1 : k2;
    var restA = Math.atan2(kneeRest[1] - hip[1], kneeRest[0] - hip[0]);
    var hipAngle = Math.atan2(knee[1] - hip[1], knee[0] - hip[0]) - restA;
    var restB = Math.atan2(ankleRest[1] - kneeRest[1], ankleRest[0] - kneeRest[0]);
    var newB = Math.atan2(tc[1] - knee[1], tc[0] - knee[0]);
    var kneeAngle = newB - restB - hipAngle;
    return { hipAngle: normDeg(deg(hipAngle)), kneeAngle: normDeg(deg(kneeAngle)), knee: knee, target: tc, reach: reach };
  }

  // ---------------- 姿态合成 ----------------
  function computePose() {
    var b = S.body;
    var Groot = Mat.mul(Mat.tr(b.root.tx, b.root.ty), Mat.mul(Mat.rotAround(rad(b.root.rot), G.rootPivot[0], G.rootPivot[1]), Mat.scaleAround(b.root.scale, G.rootPivot[0], G.rootPivot[1])));
    var Gcog = Mat.mul(Mat.tr(b.cog.tx, b.cog.ty), Mat.rotAround(rad(b.cog.rot), G.cogPivot[0], G.cogPivot[1]));
    var GM = Mat.mul(Groot, Gcog);
    var Tsp1 = Mat.rotAround(rad(b.spine1), G.pSpine1[0], G.pSpine1[1]);
    var Tsp2 = Mat.mul(Tsp1, Mat.rotAround(rad(b.spine2), G.pSpine2[0], G.pSpine2[1]));
    var Tchest = Mat.mul(Tsp2, Mat.rotAround(rad(b.chest), G.pChest[0], G.pChest[1]));
    var CM = Mat.mul(GM, Tchest);
    var Thead = Mat.mul(CM, Mat.rotAround(rad(b.head), G.headC[0], G.headC[1]));

    var armR = solveIK(G.shR, G.elR, G.wrR, [G.wrR[0] + b.handR.x, G.wrR[1] + b.handR.y], G.poleArmR);
    var armL = solveIK(G.shL, G.elL, G.wrL, [G.wrL[0] + b.handL.x, G.wrL[1] + b.handL.y], G.poleArmL);
    var TshR = Mat.mul(CM, Mat.rotAround(rad(armR.hipAngle), G.shR[0], G.shR[1]));
    var TforeR = Mat.mul(TshR, Mat.rotAround(rad(armR.kneeAngle), G.elR[0], G.elR[1]));
    var TshL = Mat.mul(CM, Mat.rotAround(rad(armL.hipAngle), G.shL[0], G.shL[1]));
    var TforeL = Mat.mul(TshL, Mat.rotAround(rad(armL.kneeAngle), G.elL[0], G.elL[1]));

    var legR = solveIK(G.hipR, G.knR, G.anR, [G.anR[0] + b.footR.x, G.anR[1] + b.footR.y], G.poleLegR);
    var legL = solveIK(G.hipL, G.knL, G.anL, [G.anL[0] + b.footL.x, G.anL[1] + b.footL.y], G.poleLegL);
    var TthighR = Mat.mul(GM, Mat.rotAround(rad(legR.hipAngle), G.hipR[0], G.hipR[1]));
    var TshinR = Mat.mul(TthighR, Mat.rotAround(rad(legR.kneeAngle), G.knR[0], G.knR[1]));
    var TfootR = Mat.mul(GM, Mat.mul(Mat.tr(legR.target[0] - G.anR[0], legR.target[1] - G.anR[1]), Mat.rotAround(rad(b.footR.rot), G.anR[0], G.anR[1])));
    var TthighL = Mat.mul(GM, Mat.rotAround(rad(legL.hipAngle), G.hipL[0], G.hipL[1]));
    var TshinL = Mat.mul(TthighL, Mat.rotAround(rad(legL.kneeAngle), G.knL[0], G.knL[1]));
    var TfootL = Mat.mul(GM, Mat.mul(Mat.tr(legL.target[0] - G.anL[0], legL.target[1] - G.anL[1]), Mat.rotAround(rad(b.footL.rot), G.anL[0], G.anL[1])));

    return {
      G: GM, Groot: Groot, Gcog: Gcog, Tsp1: Tsp1, Tsp2: Tsp2, Tchest: Tchest, C: CM, Thead: Thead,
      armR: armR, armL: armL, TshR: TshR, TforeR: TforeR, TshL: TshL, TforeL: TforeL,
      legR: legR, legL: legL, TthighR: TthighR, TshinR: TshinR, TfootR: TfootR,
      TthighL: TthighL, TshinL: TshinL, TfootL: TfootL
    };
  }

  function computeWidgets(P) {
    var b = S.body, w = {};
    w['body.root'] = { pos: [320 + b.root.tx, 622 + b.root.ty - 8 * b.root.scale], rot: b.root.rot, scale: b.root.scale };
    w['body.cog'] = { pos: Mat.pt(P.G, 320, 262), rot: b.root.rot + b.cog.rot, scale: 1 };
    w['body.spine1'] = { pos: Mat.pt(P.G, 320, 228), rot: b.root.rot + b.cog.rot + b.spine1, scale: 1 };
    w['body.spine2'] = { pos: Mat.pt(Mat.mul(P.G, P.Tsp1), 320, 206), rot: b.root.rot + b.cog.rot + b.spine1 + b.spine2, scale: 1 };
    w['body.chest'] = { pos: Mat.pt(Mat.mul(P.G, P.Tsp2), 320, 178), rot: b.root.rot + b.cog.rot + b.spine1 + b.spine2 + b.chest, scale: 1 };
    w['body.head'] = { pos: Mat.pt(P.Thead, 320, 86), rot: b.root.rot + b.cog.rot + b.spine1 + b.spine2 + b.chest + b.head, scale: 1 };
    w['body.handR'] = { pos: Mat.pt(P.C, G.wrR[0] + b.handR.x, G.wrR[1] + b.handR.y), rot: b.root.rot + b.cog.rot + b.handR.rot, scale: 1 };
    w['body.handL'] = { pos: Mat.pt(P.C, G.wrL[0] + b.handL.x, G.wrL[1] + b.handL.y), rot: b.root.rot + b.cog.rot + b.handL.rot, scale: 1 };
    w['body.footR'] = { pos: Mat.pt(P.G, G.footIconR[0] + b.footR.x, G.footIconR[1] + b.footR.y), rot: b.root.rot + b.cog.rot + b.footR.rot, scale: 1 };
    w['body.footL'] = { pos: Mat.pt(P.G, G.footIconL[0] + b.footL.x, G.footIconL[1] + b.footL.y), rot: b.root.rot + b.cog.rot + b.footL.rot, scale: 1 };
    return w;
  }

  function faceWidgetPivot(id) {
    var f = S.face;
    switch (id) {
      case 'face.jaw': return [FACE.jawRect[0] + FACE.jawRect[2] / 2, FACE.jawRect[1] + FACE.jawRect[3] / 2 + f.jaw * JAW_MAX];
      case 'face.eyeR': return [FACE.eyeRc[0] + f.gazeR.x * GAZE_MAX, FACE.eyeRc[1] + f.gazeR.y * GAZE_MAX];
      case 'face.eyeL': return [FACE.eyeLc[0] + f.gazeL.x * GAZE_MAX, FACE.eyeLc[1] + f.gazeL.y * GAZE_MAX];
      case 'face.lidR': return [(FACE.lidR.p0[0] + FACE.lidR.p2[0]) / 2, FACE.peakYR + f.blinkR * LID_MAX];
      case 'face.lidL': return [(FACE.lidL.p0[0] + FACE.lidL.p2[0]) / 2, FACE.peakYL + f.blinkL * LID_MAX];
      case 'face.browR': return [(FACE.browR.p0[0] + FACE.browR.p2[0]) / 2, FACE.peakBrowR + faceBrowOffset(f.browR)];
      case 'face.browL': return [(FACE.browL.p0[0] + FACE.browL.p2[0]) / 2, FACE.peakBrowL + faceBrowOffset(f.browL)];
    }
    return [512, 512];
  }
  function widgetPos(id) {
    if (id.indexOf('face.') === 0) return faceWidgetPivot(id);
    if (lastPose && lastPose.widgets && lastPose.widgets[id]) return lastPose.widgets[id].pos;
    return [320, 320];
  }

  // ---------------- 画布绘制 ----------------
  function drawBodyCanvas(P) {
    var ctx = cvBody.getContext('2d');
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = BG; ctx.fillRect(0, 0, 640, 640);
    function d(img, m) { ctx.setTransform(m[0], m[1], m[2], m[3], m[4], m[5]); ctx.drawImage(img, 0, 0); }
    // 腿（先画，裙摆/头发在 mid / upper 层盖住大腿根）
    d(IM.thigh_l, P.TthighR); d(IM.shin_l, P.TshinR); d(IM.foot_l, P.TfootR);
    d(IM.thigh_r, P.TthighL); d(IM.shin_r, P.TshinL); d(IM.foot_r, P.TfootL);
    // 下半身 + 上半身
    d(IM.mid, P.G);
    d(IM.upper, P.C);
    // 手臂（画面左 = 角色右）
    d(IM.arm_upper_l, P.TshR); d(IM.arm_fore_l, P.TforeR);
    d(IM.arm_upper_r, P.TshL); d(IM.arm_fore_r, P.TforeL);
    // 头
    d(IM.head, P.Thead);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  function drawFaceCanvas() {
    var ctx = cvFace.getContext('2d');
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = BG; ctx.fillRect(0, 0, 1024, 1024);
    ctx.setTransform(FS, 0, 0, FS, 0, 0);
    ctx.drawImage(IM.face_base, 0, 0);
    var f = S.face;
    function patch(key, x, y, a) {
      a = clamp(a, 0, 1);
      if (a <= 0.002) return;
      ctx.globalAlpha = a;
      ctx.drawImage(IM[key], x, y);
      ctx.globalAlpha = 1;
    }
    patch('face_patch_brow_l_up', 560, 350, f.browL.up);
    patch('face_patch_brow_l_down', 560, 350, f.browL.down);
    patch('face_patch_brow_r_up', 120, 350, f.browR.up);
    patch('face_patch_brow_r_down', 120, 350, f.browR.down);
    patch('face_patch_blink_l', 570, 540, f.blinkL);
    patch('face_patch_blink_r', 124, 540, f.blinkR);
    patch('face_patch_jaw', 320, 840, f.jaw);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  // ---------------- SVG 样式助手 ----------------
  function ctrlStroke(color, id) { return S.selected === id ? C.sel : color; }
  function ctrlFill(color, id) {
    if (S.selected === id) return rgba(C.sel, 0.16);
    return rgba(color, S.hover === id ? 0.16 : 0.07);
  }
  function ctrlWidth(id) { return S.selected === id ? 2.8 : (S.hover === id ? 2.4 : 2); }
  function ctrlAttr(color, id) {
    return 'fill="' + ctrlFill(color, id) + '" stroke="' + ctrlStroke(color, id) + '" stroke-width="' + ctrlWidth(id) + '" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke"';
  }
  function lineAttr(color, id, w) {
    return 'fill="none" stroke="' + ctrlStroke(color, id) + '" stroke-width="' + (w || 2) + '" stroke-linecap="round" stroke-linejoin="round" vector-effect="non-scaling-stroke"';
  }
  function labelFill(id) { return S.selected === id ? '#ffb454' : 'rgba(230,232,236,.62)'; }
  function labelWeight(id) { return S.selected === id ? ' font-weight="600"' : ''; }
  function labelTextAttr(id) { return 'fill="' + labelFill(id) + '" stroke="#13161b" stroke-width="3.4" stroke-linejoin="round" paint-order="stroke"' + labelWeight(id); }
  var FONT = 'Consolas, \'Microsoft YaHei\', monospace';
  function localToWorld(w, lx, ly) {
    var r = rad(w.rot || 0), c = Math.cos(r), s = Math.sin(r);
    return [w.pos[0] + lx * c - ly * s, w.pos[1] + lx * s + ly * c];
  }

  // ---------------- 人体覆盖层 ----------------
  function bodyCtrlSvg(id, w) {
    var c = CTRL_BY_ID[id], col = c.color;
    var attr = ctrlAttr(col, id), la = lineAttr(col, id, 1.8), st = ctrlStroke(col, id);
    var sel = S.selected === id;
    var inner = '';
    switch (id) {
      case 'body.root':
        inner = '<ellipse cx="0" cy="0" rx="130" ry="31" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<ellipse cx="0" cy="0" rx="116" ry="22" ' + attr + '/>' +
          '<path d="M-128 0 L-115 -5.5 L-115 5.5 Z M128 0 L115 -5.5 L115 5.5 Z" fill="' + st + '" opacity=".85" pointer-events="none"/>' +
          '<path d="M0 -29 L-5.5 -22 L5.5 -22 Z M0 29 L-5.5 22 L5.5 22 Z" fill="' + st + '" opacity=".85" pointer-events="none"/>' +
          '<ellipse cx="0" cy="0" rx="94" ry="14" fill="none" stroke="' + col + '" stroke-opacity=".42" stroke-width="1.3" stroke-dasharray="2 5" vector-effect="non-scaling-stroke" pointer-events="none"/>';
        break;
      case 'body.cog':
        inner = '<rect x="-43" y="-28" width="86" height="56" rx="11" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<rect x="-38" y="-23" width="76" height="46" rx="8" ' + attr + '/>' +
          '<path d="M0 -7 L7 0 L0 7 L-7 0 Z" ' + la + ' pointer-events="none"/>' +
          '<path d="M-17 -23 V-28 M17 -23 V-28 M-17 23 V28 M17 23 V28" ' + la + ' opacity=".7" pointer-events="none"/>';
        break;
      case 'body.spine1':
        inner = '<circle r="16" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<circle r="11" ' + attr + '/>' +
          '<circle r="2" fill="' + st + '" pointer-events="none"/>' +
          '<path d="M0 -11 V-17" ' + la + ' pointer-events="none"/>';
        break;
      case 'body.spine2':
        inner = '<circle r="18" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<circle r="12.5" ' + attr + '/>' +
          '<circle r="2.2" fill="' + st + '" pointer-events="none"/>' +
          '<path d="M0 -12.5 V-19" ' + la + ' pointer-events="none"/>';
        break;
      case 'body.chest':
        inner = '<circle r="23" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<circle r="15" ' + attr + '/>' +
          '<circle r="4" ' + la + ' pointer-events="none"/>' +
          '<path d="M0 -15 V-21 M0 15 V21 M-15 0 H-21 M15 0 H21" ' + la + ' opacity=".85" pointer-events="none"/>';
        break;
      case 'body.head':
        inner = '<ellipse rx="62" ry="58" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<ellipse rx="59" ry="55" ' + attr + '/>' +
          '<path d="M0 -66 L-7 -54 L7 -54 Z" fill="none" stroke="' + st + '" stroke-width="2" stroke-linejoin="round" vector-effect="non-scaling-stroke" pointer-events="none"/>';
        break;
      case 'body.handR': case 'body.handL':
        inner = '<rect x="-27" y="-21" width="54" height="42" rx="11" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<rect x="-22" y="-16" width="44" height="32" rx="8" ' + attr + '/>' +
          '<circle r="2.2" fill="' + st + '" pointer-events="none"/>' +
          '<path d="M-14 -16 V-20 M14 -16 V-20 M-14 16 V20 M14 16 V20" ' + la + ' opacity=".7" pointer-events="none"/>';
        break;
      case 'body.footR': case 'body.footL':
        inner = '<rect x="-39" y="-51" width="78" height="102" rx="21" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
          '<rect x="-32" y="-44" width="64" height="88" rx="16" ' + attr + '/>' +
          '<circle cx="0" cy="-19" r="6" ' + la + ' pointer-events="none"/>' +
          '<path d="M0 -13 V10 M-8 10 L0 19 L8 10" ' + la + ' pointer-events="none"/>';
        break;
    }
    return '<g data-ctrl="' + id + '" transform="translate(' + n2(w.pos[0]) + ' ' + n2(w.pos[1]) + ') rotate(' + n2(w.rot) + ') scale(' + f3(w.scale) + ')" style="cursor:grab"' + (sel ? ' filter="url(#selGlow)"' : '') + '>' + inner + '</g>';
  }

  function bodyLabelsSvg(w) {
    var out = '';
    function lab(id, lx, ly, text, anchor) {
      var ww = w[id]; if (!ww) return;
      var p = localToWorld(ww, lx, ly);
      out += '<text x="' + n2(p[0]) + '" y="' + n2(p[1]) + '" text-anchor="' + (anchor || 'middle') + '" font-size="10.5" font-family="' + FONT + '" ' + labelTextAttr(id) + ' pointer-events="none">' + text + '</text>';
    }
    lab('body.root', -132, 4, 'root', 'end');
    lab('body.cog', 0, 40, '骨盆 · COG');
    lab('body.head', 68, 5, '头', 'start');
    lab('body.handR', 0, 39, '手 IK · 右');
    lab('body.handL', 0, 39, '手 IK · 左');
    lab('body.footR', -44, 4, '脚 IK · 右', 'end');
    lab('body.footL', 44, 4, '脚 IK · 左', 'start');
    return out;
  }

  function bodySkeletonSvg(P) {
    var GM = P.G, CM = P.C;
    var t1 = Mat.mul(GM, P.Tsp1), t2 = Mat.mul(GM, P.Tsp2), tc = Mat.mul(GM, P.Tchest);
    var spine = [Mat.pt(GM, 320, 306), Mat.pt(t1, 320, 252), Mat.pt(t2, 320, 220), Mat.pt(tc, 320, 188), Mat.pt(tc, 320, 150), Mat.pt(tc, 320, 128), Mat.pt(P.Thead, 320, 46)];
    var armR = [Mat.pt(CM, 320, 170), Mat.pt(CM, G.shR[0], G.shR[1]), Mat.pt(CM, P.armR.knee[0], P.armR.knee[1]), Mat.pt(P.TforeR, G.wrR[0], G.wrR[1]), Mat.pt(P.TforeR, G.tipR[0], G.tipR[1])];
    var armL = [Mat.pt(CM, 320, 170), Mat.pt(CM, G.shL[0], G.shL[1]), Mat.pt(CM, P.armL.knee[0], P.armL.knee[1]), Mat.pt(P.TforeL, G.wrL[0], G.wrL[1]), Mat.pt(P.TforeL, G.tipL[0], G.tipL[1])];
    var legR = [Mat.pt(GM, 320, 306), Mat.pt(P.TthighR, G.hipR[0], G.hipR[1]), Mat.pt(P.TshinR, G.knR[0], G.knR[1]), Mat.pt(P.TfootR, G.anR[0], G.anR[1]), Mat.pt(P.TfootR, G.toeR[0], G.toeR[1])];
    var legL = [Mat.pt(GM, 320, 306), Mat.pt(P.TthighL, G.hipL[0], G.hipL[1]), Mat.pt(P.TshinL, G.knL[0], G.knL[1]), Mat.pt(P.TfootL, G.anL[0], G.anL[1]), Mat.pt(P.TfootL, G.toeL[0], G.toeL[1])];
    function pts(arr) { return arr.map(function (p) { return n2(p[0]) + ',' + n2(p[1]); }).join(' '); }
    function line(arr, col) {
      var s = '<polyline points="' + pts(arr) + '" fill="none" stroke="' + col + '" stroke-width="2.2" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke" opacity=".9"/>';
      arr.forEach(function (p, i) {
        if (i === 0 && col === C.amber) return;
        s += '<circle cx="' + n2(p[0]) + '" cy="' + n2(p[1]) + '" r="3.4" fill="' + BG + '" stroke="' + col + '" stroke-width="1.8" vector-effect="non-scaling-stroke"/>';
      });
      return s;
    }
    var root = '<line x1="' + n2(Mat.pt(GM, 320, 606)[0]) + '" y1="' + n2(Mat.pt(GM, 320, 606)[1]) + '" x2="' + n2(spine[0][0]) + '" y2="' + n2(spine[0][1]) + '" stroke="' + C.amber + '" stroke-width="2" stroke-dasharray="3 4" vector-effect="non-scaling-stroke" opacity=".7"/>';
    return '<g pointer-events="none" opacity=".92">' + root + line(spine, C.amber) + line(armR, C.pink) + line(armL, C.blue) + line(legR, C.pink) + line(legL, C.blue) + '</g>';
  }

  function poleMarker(poleW, jointW, col, text) {
    return '<g pointer-events="none">' +
      '<line x1="' + n2(jointW[0]) + '" y1="' + n2(jointW[1]) + '" x2="' + n2(poleW[0]) + '" y2="' + n2(poleW[1]) + '" stroke="' + col + '" stroke-width="1.4" stroke-dasharray="3 3" opacity=".75" vector-effect="non-scaling-stroke"/>' +
      '<path d="M' + n2(poleW[0]) + ' ' + n2(poleW[1] - 6) + ' L' + n2(poleW[0] + 6) + ' ' + n2(poleW[1]) + ' L' + n2(poleW[0]) + ' ' + n2(poleW[1] + 6) + ' L' + n2(poleW[0] - 6) + ' ' + n2(poleW[1]) + ' Z" fill="' + BG + '" stroke="' + col + '" stroke-width="1.8" vector-effect="non-scaling-stroke"/>' +
      '<circle cx="' + n2(poleW[0]) + '" cy="' + n2(poleW[1]) + '" r="1.6" fill="' + col + '"/>' +
      '<text x="' + n2(poleW[0] + 10) + '" y="' + n2(poleW[1] + 4) + '" font-size="10" font-family="' + FONT + '" fill="' + col + '" stroke="#13161b" stroke-width="3" stroke-linejoin="round" paint-order="stroke">' + text + '</text>' +
      '</g>';
  }

  function bodyPoleSvg(id, P) {
    if (id === 'body.handR' || id === 'body.handL') {
      var side = id === 'body.handR' ? 'R' : 'L';
      var arm = side === 'R' ? P.armR : P.armL;
      var poleW = Mat.pt(P.C, side === 'R' ? G.poleArmR[0] : G.poleArmL[0], side === 'R' ? G.poleArmR[1] : G.poleArmL[1]);
      var elbowW = Mat.pt(P.C, arm.knee[0], arm.knee[1]);
      return poleMarker(poleW, elbowW, CTRL_BY_ID[id].color, '肘极向');
    }
    if (id === 'body.footR' || id === 'body.footL') {
      var sideF = id === 'body.footR' ? 'R' : 'L';
      var leg = sideF === 'R' ? P.legR : P.legL;
      var poleF = Mat.pt(P.G, sideF === 'R' ? G.poleLegR[0] : G.poleLegL[0], sideF === 'R' ? G.poleLegR[1] : G.poleLegL[1]);
      var kneeW = Mat.pt(P.G, leg.knee[0], leg.knee[1]);
      return poleMarker(poleF, kneeW, CTRL_BY_ID[id].color, '膝极向');
    }
    return '';
  }

  function bodyGizmoSvg(id, w) {
    if (!w) return '';
    var c = CTRL_BY_ID[id];
    var m = S.modal && S.modal.id === id ? S.modal : null;
    var px = w.pos[0], py = w.pos[1];
    if (c.kind === 'rotate') {
      var act = m && m.axis ? m.axis : '';
      function rop(ax) { return m && act && act !== ax ? 0.3 : 0.95; }
      function rw(ax) { return (m && act === ax) ? 3.8 : (ax === 'Y' ? 2.5 : 2.2); }
      return '<g transform="translate(' + n2(px) + ' ' + n2(py) + ')">' +
        '<g data-gizmo="rot" data-axis="Y" style="cursor:alias"><circle r="30" fill="none" stroke="#6fd35f" stroke-width="' + rw('Y') + '" opacity="' + rop('Y') + '" pointer-events="none"/><circle r="30" fill="none" stroke="rgba(0,0,0,0)" stroke-width="16" pointer-events="stroke"/></g>' +
        '<g data-gizmo="rot" data-axis="X" style="cursor:alias"><ellipse rx="10" ry="30" fill="none" stroke="#ff5f56" stroke-width="' + rw('X') + '" opacity="' + rop('X') + '" pointer-events="none"/><ellipse rx="10" ry="30" fill="none" stroke="rgba(0,0,0,0)" stroke-width="14" pointer-events="stroke"/></g>' +
        '<g data-gizmo="rot" data-axis="Z" style="cursor:alias"><ellipse rx="30" ry="10" fill="none" stroke="#4f8ff7" stroke-width="' + rw('Z') + '" opacity="' + rop('Z') + '" pointer-events="none"/><ellipse rx="30" ry="10" fill="none" stroke="rgba(0,0,0,0)" stroke-width="14" pointer-events="stroke"/></g>' +
        '</g>';
    }
    var actM = m && m.axis ? m.axis : '';
    var dimX = m && actM && actM !== 'X' ? 0.3 : 0.95;
    var dimZ = m && actM && actM !== 'Z' && actM !== 'Y' ? 0.3 : 0.95;
    var len = 46;
    return '<g transform="translate(' + n2(px) + ' ' + n2(py) + ')">' +
      '<g data-gizmo="move" data-axis="X" style="cursor:ew-resize">' +
      '<line x1="16" y1="0" x2="' + (len + 8) + '" y2="0" stroke="rgba(0,0,0,0)" stroke-width="18" pointer-events="stroke"/>' +
      '<line x1="0" y1="0" x2="' + len + '" y2="0" stroke="#ff5f56" stroke-width="' + ((m && actM === 'X') ? 3.8 : 2.6) + '" opacity="' + dimX + '" pointer-events="none"/>' +
      '<path d="M' + (len + 11) + ' 0 L' + len + ' -6 L' + len + ' 6 Z" fill="#ff5f56" opacity="' + dimX + '" pointer-events="none"/></g>' +
      '<g data-gizmo="move" data-axis="Z" style="cursor:ns-resize">' +
      '<line x1="0" y1="-16" x2="0" y2="-' + (len + 8) + '" stroke="rgba(0,0,0,0)" stroke-width="18" pointer-events="stroke"/>' +
      '<line x1="0" y1="0" x2="0" y2="-' + len + '" stroke="#4f8ff7" stroke-width="' + ((m && (actM === 'Z' || actM === 'Y')) ? 3.8 : 2.6) + '" opacity="' + dimZ + '" pointer-events="none"/>' +
      '<path d="M0 -' + (len + 11) + ' L-6 -' + len + ' L6 -' + len + ' Z" fill="#4f8ff7" opacity="' + dimZ + '" pointer-events="none"/></g>' +
      '<circle r="4" fill="#e6e8ec" opacity=".85" pointer-events="none"/>' +
      '</g>';
  }

  var FILTER_DEFS = '<defs><filter id="selGlow" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="2.6" result="b"/><feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge></filter></defs>';
  var FILTER_DEFS_F = '<defs><filter id="selGlowF" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="2.6" result="b"/><feMerge><feMergeNode in="b"/><feMergeNode in="SourceGraphic"/></feMerge></filter></defs>';

  function overlayBodyHTML(P) {
    var w = P.widgets;
    var out = FILTER_DEFS + '<rect x="0" y="0" width="640" height="640" fill="rgba(0,0,0,0)" data-bg="1"/>';
    if (S.showBones) out += bodySkeletonSvg(P);
    BODY_IDS.forEach(function (id) { out += bodyCtrlSvg(id, w[id]); });
    if (S.selected && S.selected.indexOf('body.') === 0) out += bodyPoleSvg(S.selected, P);
    if (S.showLabels) out += bodyLabelsSvg(w);
    if (S.selected && S.selected.indexOf('body.') === 0) out += bodyGizmoSvg(S.selected, w[S.selected]);
    return out;
  }

  // ---------------- 面部覆盖层 ----------------
  function faceArcGroup(id, geo, dy) {
    var c = CTRL_BY_ID[id], col = c.color, sel = S.selected === id;
    var d = 'M' + n2(geo.p0[0]) + ' ' + n2(geo.p0[1]) + ' Q' + n2(geo.c[0]) + ' ' + n2(geo.c[1]) + ' ' + n2(geo.p2[0]) + ' ' + n2(geo.p2[1]);
    var pk = [(geo.p0[0] + 2 * geo.c[0] + geo.p2[0]) / 4, (geo.p0[1] + 2 * geo.c[1] + geo.p2[1]) / 4];
    var st = ctrlStroke(col, id);
    var inner = '<path d="' + d + '" fill="none" stroke="rgba(0,0,0,0)" stroke-width="24" stroke-linecap="round" pointer-events="stroke" style="cursor:ns-resize"/>' +
      '<path d="' + d + '" ' + lineAttr(col, id, 2.4) + ' pointer-events="none"/>' +
      '<circle cx="' + n2(geo.p0[0]) + '" cy="' + n2(geo.p0[1]) + '" r="4.5" fill="' + BG + '" stroke="' + st + '" stroke-width="2" pointer-events="none"/>' +
      '<circle cx="' + n2(geo.p2[0]) + '" cy="' + n2(geo.p2[1]) + '" r="4.5" fill="' + BG + '" stroke="' + st + '" stroke-width="2" pointer-events="none"/>' +
      '<circle cx="' + n2(pk[0]) + '" cy="' + n2(pk[1]) + '" r="4" fill="' + BG + '" stroke="' + st + '" stroke-width="2" pointer-events="none"/>';
    return '<g data-ctrl="' + id + '" transform="translate(0 ' + n2(dy) + ')" style="cursor:ns-resize"' + (sel ? ' filter="url(#selGlowF)"' : '') + '>' + inner + '</g>';
  }

  function faceEyeSvg(id, center, gaze) {
    var c = CTRL_BY_ID[id], col = c.color, sel = S.selected === id;
    var ox = gaze.x * GAZE_MAX, oy = gaze.y * GAZE_MAX, st = ctrlStroke(col, id);
    var inner = '<circle r="40" ' + ctrlAttr(col, id) + '/>' +
      '<path d="M0 -34 V-26 M0 34 V26 M-34 0 H-26 M34 0 H26" ' + lineAttr(col, id, 1.8) + ' opacity=".9" pointer-events="none"/>' +
      '<circle cx="' + n2(ox) + '" cy="' + n2(oy) + '" r="7.5" fill="' + st + '" stroke="' + BG + '" stroke-width="1.6" pointer-events="none"/>' +
      '<circle cx="' + n2(ox) + '" cy="' + n2(oy) + '" r="2" fill="' + BG + '" opacity=".55" pointer-events="none"/>';
    return '<g data-ctrl="' + id + '" transform="translate(' + n2(center[0]) + ' ' + n2(center[1]) + ')" style="cursor:move"' + (sel ? ' filter="url(#selGlowF)"' : '') + '>' + inner + '</g>';
  }

  function faceJawSvg() {
    var id = 'face.jaw', c = CTRL_BY_ID[id], col = c.color, sel = S.selected === id;
    var r = FACE.jawRect, dy = S.face.jaw * JAW_MAX;
    var cx = r[0] + r[2] / 2, cy = r[1] + r[3] / 2;
    var inner = '<rect x="' + n2(r[0] - 5) + '" y="' + n2(r[1] - 5) + '" width="' + n2(r[2] + 10) + '" height="' + n2(r[3] + 10) + '" rx="22" fill="rgba(0,0,0,0)" stroke="none" pointer-events="all"/>' +
      '<rect x="' + n2(r[0]) + '" y="' + n2(r[1]) + '" width="' + n2(r[2]) + '" height="' + n2(r[3]) + '" rx="16" ' + ctrlAttr(col, id) + '/>' +
      '<path d="M' + n2(cx - 12) + ' ' + n2(cy - 9) + ' l12 11 l12 -11 M' + n2(cx - 12) + ' ' + n2(cy + 3) + ' l12 11 l12 -11" ' + lineAttr(col, id, 2.2) + ' pointer-events="none"/>' +
      (S.showLabels ? '<text x="' + n2(r[0] + r[2] + 14) + '" y="' + n2(cy + 6) + '" font-size="17" font-family="' + FONT + '" ' + labelTextAttr(id) + ' pointer-events="none">下颌 · jaw</text>' : '');
    return '<g data-ctrl="' + id + '" transform="translate(0 ' + n2(dy) + ')" style="cursor:ns-resize"' + (sel ? ' filter="url(#selGlowF)"' : '') + '>' + inner + '</g>';
  }

  function faceLabelsSvg() {
    var out = '';
    function t(x, y, s, anchor, id) {
      out += '<text x="' + n2(x) + '" y="' + n2(y) + '" text-anchor="' + anchor + '" font-size="16" font-family="' + FONT + '" ' + labelTextAttr(id) + ' pointer-events="none">' + s + '</text>';
    }
    t(FACE.eyeRc[0], FACE.eyeRc[1] + 72, '眼 · R', 'middle', 'face.eyeR');
    t(FACE.eyeLc[0], FACE.eyeLc[1] + 72, '眼 · L', 'middle', 'face.eyeL');
    t(FACE.lidR.p0[0] - 12, FACE.lidR.p0[1] + 4, '睑 · R', 'end', 'face.lidR');
    t(FACE.lidL.p2[0] + 12, FACE.lidL.p2[1] + 4, '睑 · L', 'start', 'face.lidL');
    t(FACE.browR.p0[0] - 12, FACE.browR.p0[1] + 4, '眉 · R', 'end', 'face.browR');
    t(FACE.browL.p2[0] + 12, FACE.browL.p2[1] + 4, '眉 · L', 'start', 'face.browL');
    return out;
  }

  function faceArrowGizmo(x, y) {
    return '<g data-gizmo="move" data-axis="Z" transform="translate(' + n2(x) + ' ' + n2(y) + ')" style="cursor:ns-resize">' +
      '<line x1="0" y1="-24" x2="0" y2="24" stroke="rgba(0,0,0,0)" stroke-width="22" pointer-events="stroke"/>' +
      '<line x1="0" y1="-18" x2="0" y2="18" stroke="#4f8ff7" stroke-width="2.6" pointer-events="none"/>' +
      '<path d="M0 -29 L-6 -18 L6 -18 Z M0 29 L-6 18 L6 18 Z" fill="#4f8ff7" pointer-events="none"/>' +
      '<circle r="3.2" fill="#13161b" stroke="#4f8ff7" stroke-width="2" pointer-events="none"/>' +
      '</g>';
  }

  function faceSkeletonSvg() {
    function q(x, y) { return n2(x * FS) + ' ' + n2(y * FS); }
    function arc(x0, y0, cx, cy, x1, y1, col) {
      return '<path d="M' + q(x0, y0) + ' Q' + q(cx, cy) + ' ' + q(x1, y1) + '" fill="none" stroke="' + col + '" stroke-width="2.2" vector-effect="non-scaling-stroke" opacity=".85"/>';
    }
    var s = '<g pointer-events="none" opacity=".92">';
    s += '<polyline points="' + q(430, 740) + ' ' + q(512, 1000) + '" fill="none" stroke="' + C.amber + '" stroke-width="2.2" vector-effect="non-scaling-stroke"/>';
    s += '<line x1="' + n2(262 * FS) + '" y1="' + n2(622 * FS) + '" x2="' + n2(338 * FS) + '" y2="' + n2(622 * FS) + '" stroke="' + C.pink + '" stroke-width="2.2" vector-effect="non-scaling-stroke"/>';
    s += '<line x1="' + n2(670 * FS) + '" y1="' + n2(622 * FS) + '" x2="' + n2(746 * FS) + '" y2="' + n2(622 * FS) + '" stroke="' + C.blue + '" stroke-width="2.2" vector-effect="non-scaling-stroke"/>';
    s += arc(198, 500, 302, 436, 412, 496, C.pink);
    s += arc(608, 498, 726, 436, 846, 492, C.blue);
    s += arc(204, 586, 300, 528, 396, 586, C.pink);
    s += arc(612, 586, 708, 528, 804, 586, C.blue);
    s += '<circle cx="' + n2(300 * FS) + '" cy="' + n2(622 * FS) + '" r="3.4" fill="' + BG + '" stroke="' + C.pink + '" stroke-width="2" vector-effect="non-scaling-stroke"/>';
    s += '<circle cx="' + n2(708 * FS) + '" cy="' + n2(622 * FS) + '" r="3.4" fill="' + BG + '" stroke="' + C.blue + '" stroke-width="2" vector-effect="non-scaling-stroke"/>';
    s += '</g>';
    return s;
  }

  function overlayFaceHTML() {
    var f = S.face;
    var out = FILTER_DEFS_F + '<rect x="0" y="0" width="1024" height="1024" fill="rgba(0,0,0,0)" data-bg="1"/>';
    if (S.showBones) out += faceSkeletonSvg();
    out += faceArcGroup('face.browR', FACE.browR, faceBrowOffset(f.browR));
    out += faceArcGroup('face.browL', FACE.browL, faceBrowOffset(f.browL));
    out += faceArcGroup('face.lidR', FACE.lidR, f.blinkR * LID_MAX);
    out += faceArcGroup('face.lidL', FACE.lidL, f.blinkL * LID_MAX);
    out += faceEyeSvg('face.eyeR', FACE.eyeRc, f.gazeR);
    out += faceEyeSvg('face.eyeL', FACE.eyeLc, f.gazeL);
    out += faceJawSvg();
    if (S.showLabels) out += faceLabelsSvg();
    var selId = S.selected;
    if (selId && selId.indexOf('face.') === 0) {
      var piv = faceWidgetPivot(selId);
      if (selId === 'face.jaw') out += faceArrowGizmo(FACE.jawRect[0] - 32, FACE.jawRect[1] + FACE.jawRect[3] / 2 + f.jaw * JAW_MAX);
      else if (selId === 'face.lidL' || selId === 'face.lidR' || selId === 'face.browL' || selId === 'face.browR') out += faceArrowGizmo(piv[0], piv[1] - 30);
    }
    return out;
  }

  // ---------------- 取值 / 赋值 ----------------
  function getRotValue(id) {
    var b = S.body;
    switch (id) {
      case 'body.spine1': return b.spine1;
      case 'body.spine2': return b.spine2;
      case 'body.chest': return b.chest;
      case 'body.head': return b.head;
      case 'body.root': return b.root.rot;
      case 'body.cog': return b.cog.rot;
      case 'body.handR': return b.handR.rot;
      case 'body.handL': return b.handL.rot;
      case 'body.footR': return b.footR.rot;
      case 'body.footL': return b.footL.rot;
    }
    return 0;
  }
  function applyRotateValue(id, v) {
    var b = S.body;
    switch (id) {
      case 'body.spine1': b.spine1 = normDeg(v); break;
      case 'body.spine2': b.spine2 = normDeg(v); break;
      case 'body.chest': b.chest = normDeg(v); break;
      case 'body.head': b.head = normDeg(v); break;
      case 'body.root': b.root.rot = normDeg(v); break;
      case 'body.cog': b.cog.rot = normDeg(v); break;
      case 'body.handR': b.handR.rot = normDeg(v); break;
      case 'body.handL': b.handL.rot = normDeg(v); break;
      case 'body.footR': b.footR.rot = normDeg(v); break;
      case 'body.footL': b.footL.rot = normDeg(v); break;
    }
  }
  function getMoveState(id) {
    var b = S.body, f = S.face;
    switch (id) {
      case 'body.root': return [b.root.tx, b.root.ty];
      case 'body.cog': return [b.cog.tx, b.cog.ty];
      case 'body.handR': return [b.handR.x, b.handR.y];
      case 'body.handL': return [b.handL.x, b.handL.y];
      case 'body.footR': return [b.footR.x, b.footR.y];
      case 'body.footL': return [b.footL.x, b.footL.y];
      case 'face.jaw': return [0, f.jaw * JAW_MAX];
      case 'face.lidL': return [0, f.blinkL * LID_MAX];
      case 'face.lidR': return [0, f.blinkR * LID_MAX];
      case 'face.browL': return [0, faceBrowOffset(f.browL)];
      case 'face.browR': return [0, faceBrowOffset(f.browR)];
      case 'face.eyeL': return [f.gazeL.x * GAZE_MAX, f.gazeL.y * GAZE_MAX];
      case 'face.eyeR': return [f.gazeR.x * GAZE_MAX, f.gazeR.y * GAZE_MAX];
    }
    return [0, 0];
  }
  function setMoveXY(id, x, y) {
    var b = S.body, f = S.face;
    switch (id) {
      case 'body.root': b.root.tx = x; b.root.ty = y; break;
      case 'body.cog': b.cog.tx = x; b.cog.ty = y; break;
      case 'body.handR': b.handR.x = x; b.handR.y = y; break;
      case 'body.handL': b.handL.x = x; b.handL.y = y; break;
      case 'body.footR': b.footR.x = x; b.footR.y = y; break;
      case 'body.footL': b.footL.x = x; b.footL.y = y; break;
      case 'face.jaw': f.jaw = clamp(y / JAW_MAX, 0, 1); break;
      case 'face.lidL': f.blinkL = clamp(y / LID_MAX, 0, 1); break;
      case 'face.lidR': f.blinkR = clamp(y / LID_MAX, 0, 1); break;
      case 'face.browL': setBrow(f.browL, y); break;
      case 'face.browR': setBrow(f.browR, y); break;
      case 'face.eyeL': f.gazeL.x = clamp(x / GAZE_MAX, -1, 1); f.gazeL.y = clamp(y / GAZE_MAX, -1, 1); break;
      case 'face.eyeR': f.gazeR.x = clamp(x / GAZE_MAX, -1, 1); f.gazeR.y = clamp(y / GAZE_MAX, -1, 1); break;
    }
  }
  function supportsRotate(c) { return c.kind === 'rotate' || c.kind === 'root' || c.kind === 'move' || c.kind === 'ik-hand' || c.kind === 'ik-foot'; }
  function supportsMove(c) { return c.kind !== 'rotate'; }
  function supportsScale(c) { return c.kind === 'root'; }

  // ---------------- 模态变换 ----------------
  function startModal(kind, id, opts) {
    opts = opts || {};
    var c = CTRL_BY_ID[id]; if (!c) return;
    var m = {
      kind: kind, id: id, axis: opts.axis || null, ringDrag: !!opts.ringDrag, pressDriven: !!opts.pressDriven,
      startMouse: (opts.startMouse || S.lastMouse[S.view]).slice(),
      snapshot: { body: JSON.parse(JSON.stringify(S.body)), face: JSON.parse(JSON.stringify(S.face)) },
      startAngle: 0, startXY: [0, 0], startScale: S.body.root.scale,
      numBuf: '', inputMode: false, value: 0, dx: 0, dy: 0,
      pivot: opts.pivot || null
    };
    if (kind === 'rotate') m.startAngle = getRotValue(id);
    if (kind === 'move') m.startXY = getMoveState(id);
    if (kind === 'scale') { m.pivot = opts.pivot || widgetPos(id); m.startScale = S.body.root.scale; }
    S.modal = m;
    S.press = null;
  }
  function updateModal(pt) {
    var m = S.modal; if (!m) return;
    var dx = pt[0] - m.startMouse[0], dy = pt[1] - m.startMouse[1];
    if (m.kind === 'rotate') {
      var delta;
      if (m.numBuf !== '' && /^-?\d*\.?\d+$/.test(m.numBuf)) {
        delta = parseFloat(m.numBuf); m.inputMode = true;
      } else {
        m.inputMode = false;
        if (m.ringDrag && m.pivot) {
          var a0 = Math.atan2(m.startMouse[1] - m.pivot[1], m.startMouse[0] - m.pivot[0]);
          var a1 = Math.atan2(pt[1] - m.pivot[1], pt[0] - m.pivot[0]);
          delta = normDeg(deg(a1 - a0));
        } else {
          delta = dx * 0.45;
        }
      }
      m.value = delta;
      applyRotateValue(m.id, m.startAngle + delta);
    } else if (m.kind === 'move') {
      m.dx = dx; m.dy = dy;
      var id = m.id, sx = m.startXY[0], sy = m.startXY[1];
      if (id === 'face.jaw' || id === 'face.lidL' || id === 'face.lidR' || id === 'face.browL' || id === 'face.browR') {
        setMoveXY(id, sx, sy + dy);
      } else {
        var nx = sx + dx, ny = sy + dy;
        if (m.axis === 'X') ny = sy;
        else if (m.axis === 'Z' || m.axis === 'Y') nx = sx;
        setMoveXY(id, nx, ny);
      }
    } else if (m.kind === 'scale') {
      var p = m.pivot || [320, 620];
      var d0 = Math.max(Math.hypot(m.startMouse[0] - p[0], m.startMouse[1] - p[1]), 8);
      var d1 = Math.hypot(pt[0] - p[0], pt[1] - p[1]);
      var ns = clamp(m.startScale * (d1 / d0), 0.55, 1.4);
      m.value = ns / m.startScale;
      S.body.root.scale = ns;
    }
  }
  function confirmModal() {
    if (!S.modal) return;
    S.modal = null;
    render();
  }
  function cancelModal() {
    var m = S.modal; if (!m) return;
    S.body = m.snapshot.body; S.face = m.snapshot.face;
    S.modal = null;
    render();
  }

  function resetSelected(kindKey) {
    var id = S.selected; if (!id) return;
    var c = CTRL_BY_ID[id];
    if (kindKey === 'r') {
      if (!supportsRotate(c)) { flash(c.name + ' 没有旋转量'); return; }
      applyRotateValue(id, 0);
    } else if (kindKey === 'g') {
      if (id === 'body.spine1' || id === 'body.spine2' || id === 'body.chest' || id === 'body.head') { flash(c.name + ' 没有位置量'); return; }
      setMoveXY(id, 0, 0);
    } else if (kindKey === 's') {
      if (!supportsScale(c)) { flash('缩放仅作用于 root'); return; }
      S.body.root.scale = 1;
    }
    render();
  }

  function flash(msg) {
    S.msg = msg;
    if (S.msgTimer) clearTimeout(S.msgTimer);
    S.msgTimer = setTimeout(function () { S.msg = null; if (!S.modal) renderStatus(); }, 2400);
    renderStatus();
  }
  function resetAll() {
    var keepView = S.view, keepBones = S.showBones, keepLabels = S.showLabels;
    S = defaultState();
    S.view = keepView; S.showBones = keepBones; S.showLabels = keepLabels;
    render();
    flash('已复位全部姿态');
  }
  function switchView(v) {
    if (S.view === v) return;
    if (S.modal) cancelModal();
    S.view = v; S.hover = null; S.press = null;
    if (S.selected && CTRL_BY_ID[S.selected].view !== v) S.selected = null;
    render();
  }
  function selectController(id) {
    var c = CTRL_BY_ID[id]; if (!c) return;
    if (S.view !== c.view) { S.view = c.view; S.hover = null; }
    S.selected = id;
    render();
  }

  // ---------------- 面板 / 状态栏 ----------------
  function listValue(id) {
    var b = S.body, f = S.face;
    switch (id) {
      case 'body.root':
        if (b.root.tx || b.root.ty) return 'Δ' + Math.round(b.root.tx) + ',' + Math.round(b.root.ty);
        if (b.root.scale !== 1) return '×' + b.root.scale.toFixed(2);
        return b.root.rot ? fmtDeg0(b.root.rot) : '0';
      case 'body.cog': return (b.cog.tx || b.cog.ty) ? ('Δ' + Math.round(b.cog.tx) + ',' + Math.round(b.cog.ty)) : fmtDeg0(b.cog.rot);
      case 'body.spine1': return fmtDeg1(b.spine1);
      case 'body.spine2': return fmtDeg1(b.spine2);
      case 'body.chest': return fmtDeg1(b.chest);
      case 'body.head': return fmtDeg1(b.head);
      case 'body.handR': return Math.round(b.handR.x) + ',' + Math.round(b.handR.y);
      case 'body.handL': return Math.round(b.handL.x) + ',' + Math.round(b.handL.y);
      case 'body.footR': return Math.round(b.footR.x) + ',' + Math.round(b.footR.y);
      case 'body.footL': return Math.round(b.footL.x) + ',' + Math.round(b.footL.y);
      case 'face.jaw': return Math.round(f.jaw * 100) + '%';
      case 'face.eyeL': return f.gazeL.x.toFixed(1) + ',' + f.gazeL.y.toFixed(1);
      case 'face.eyeR': return f.gazeR.x.toFixed(1) + ',' + f.gazeR.y.toFixed(1);
      case 'face.lidL': return Math.round(f.blinkL * 100) + '%';
      case 'face.lidR': return Math.round(f.blinkR * 100) + '%';
      case 'face.browL': return '↑' + Math.round(f.browL.up * 100) + ' ↓' + Math.round(f.browL.down * 100);
      case 'face.browR': return '↑' + Math.round(f.browR.up * 100) + ' ↓' + Math.round(f.browR.down * 100);
    }
    return '';
  }
  function renderList() {
    if (!ctrlList) return;
    var html = '';
    ['人体', '面部'].forEach(function (g, gi) {
      if (gi > 0) html += '<div class="list-sep"></div>';
      var items = CONTROLLERS.filter(function (c) { return c.group === g; });
      html += '<div class="group-h" style="margin-top:2px"><span>' + g + '</span><span class="cnt">' + items.length + '</span></div>';
      items.forEach(function (c) {
        html += '<div class="crow' + (S.selected === c.id ? ' sel' : '') + '" data-ctrl-row="' + c.id + '" title="' + esc(c.map) + '"><span class="dot" style="background:' + c.color + '"></span><span class="nm">' + c.name + '</span><span class="val">' + listValue(c.id) + '</span></div>';
      });
    });
    ctrlList.innerHTML = html;
  }

  function valueLines(id) {
    var b = S.body, f = S.face, P = lastPose, lines = [];
    switch (id) {
      case 'body.root':
        lines.push(['位移', 'X ' + fmtSigned(b.root.tx, 0) + ' · Y ' + fmtSigned(b.root.ty, 0)]);
        lines.push(['旋转', fmtDeg(b.root.rot)]);
        lines.push(['缩放', '× ' + b.root.scale.toFixed(2)]);
        break;
      case 'body.cog':
        lines.push(['位移', 'X ' + fmtSigned(b.cog.tx, 0) + ' · Y ' + fmtSigned(b.cog.ty, 0)]);
        lines.push(['旋转', fmtDeg(b.cog.rot)]);
        break;
      case 'body.spine1': case 'body.spine2': case 'body.chest': case 'body.head':
        lines.push(['旋转', fmtDeg(b[id.split('.')[1]])]);
        break;
      case 'body.handR': case 'body.handL': {
        var side = id === 'body.handR' ? 'R' : 'L', h = b['hand' + side];
        lines.push(['IK 目标', 'ΔX ' + fmtSigned(h.x, 0) + ' · ΔY ' + fmtSigned(h.y, 0)]);
        lines.push(['手掌朝向', fmtDeg(h.rot)]);
        if (P) {
          var arm = side === 'R' ? P.armR : P.armL;
          lines.push(['解算', '肩 ' + fmtDeg(arm.hipAngle) + ' · 肘 ' + fmtDeg(arm.kneeAngle) + (arm.reach === 'max' ? ' · 已到最大伸展' : (arm.reach === 'min' ? ' · 已到最小折叠' : ''))]);
        }
        break;
      }
      case 'body.footR': case 'body.footL': {
        var sideF = id === 'body.footR' ? 'R' : 'L', ft = b['foot' + sideF];
        lines.push(['IK 目标', 'ΔX ' + fmtSigned(ft.x, 0) + ' · ΔY ' + fmtSigned(ft.y, 0)]);
        lines.push(['脚掌俯仰', fmtDeg(ft.rot)]);
        if (P) {
          var leg = sideF === 'R' ? P.legR : P.legL;
          lines.push(['解算', '髋 ' + fmtDeg(leg.hipAngle) + ' · 膝 ' + fmtDeg(leg.kneeAngle) + (leg.reach === 'max' ? ' · 已到最大伸展' : (leg.reach === 'min' ? ' · 已到最大弯曲' : ''))]);
        }
        break;
      }
      case 'face.jaw': lines.push(['张口', Math.round(f.jaw * 100) + '%']); break;
      case 'face.eyeL': case 'face.eyeR': {
        var g = id === 'face.eyeL' ? f.gazeL : f.gazeR;
        lines.push(['注视', '偏航 ' + fmtSigned(g.x, 2) + ' · 俯仰 ' + fmtSigned(g.y, 2)]);
        break;
      }
      case 'face.lidL': case 'face.lidR': {
        var lv = id === 'face.lidL' ? f.blinkL : f.blinkR;
        lines.push(['闭合', Math.round(lv * 100) + '%']);
        break;
      }
      case 'face.browL': case 'face.browR': {
        var bv = id === 'face.browL' ? f.browL : f.browR;
        lines.push(['抬高 / 下压', Math.round(bv.up * 100) + '% / ' + Math.round(bv.down * 100) + '%']);
        break;
      }
    }
    return lines;
  }
  function renderDetail() {
    var el = $('#detail'); if (!el) return;
    var badge = $('#selBadge');
    var id = S.selected;
    if (!id) {
      if (badge) badge.textContent = '未选中';
      el.innerHTML = '<div class="detail-empty"><b>未选中控制器</b><br>点击视口里的圈 / 框 / 弧线，或点左侧列表选中。选中后出现 Gizmo，可直接拖拽，也可用 <span class="kbd">R</span> / <span class="kbd">G</span> / <span class="kbd">S</span>。</div>';
      return;
    }
    var c = CTRL_BY_ID[id];
    if (badge) badge.textContent = c.group + ' · ' + c.kind.replace('face-', '').toUpperCase();
    var html = '';
    html += '<div class="kv"><span class="k">控制器</span><span class="v hot"><span style="display:inline-block;width:8px;height:8px;border-radius:50%;margin-right:6px;background:' + c.color + '"></span>' + c.name + '</span></div>';
    html += '<div class="kv"><span class="k">映射</span><span class="v mono">' + esc(c.map) + '</span></div>';
    valueLines(id).forEach(function (l) {
      html += '<div class="kv"><span class="k">' + l[0] + '</span><span class="v mono' + (l[0] === '解算' ? '' : ' hot') + '">' + l[1] + '</span></div>';
    });
    html += '<div class="kv"><span class="k">操作</span><div class="keychips">' + c.keys.map(function (k) { return '<span class="chip">' + k + '</span>'; }).join('') + '</div></div>';
    html += '<div class="note-xs">' + c.tip + '</div>';
    el.innerHTML = html;
  }

  function kbd(s) { return '<span class="kbd">' + s + '</span>'; }

  function renderStatus() {
    if (!statusbar) return;
    var m = S.modal;
    if (m) {
      var c = CTRL_BY_ID[m.id];
      var lead = m.kind === 'rotate' ? '旋转' : (m.kind === 'move' ? '移动' : '缩放');
      var valTxt = '';
      if (m.kind === 'rotate') {
        valTxt = fmtDeg(m.value) + (m.inputMode ? '（输入 ' + esc(m.numBuf) + '°）' : '');
      } else if (m.kind === 'move') {
        if (m.id === 'face.jaw') valTxt = '张口 ' + Math.round(S.face.jaw * 100) + '%';
        else if (m.id === 'face.lidL' || m.id === 'face.lidR') { var lv = m.id === 'face.lidL' ? S.face.blinkL : S.face.blinkR; valTxt = '闭合 ' + Math.round(lv * 100) + '%'; }
        else if (m.id === 'face.browL' || m.id === 'face.browR') { var bv = m.id === 'face.browL' ? S.face.browL : S.face.browR; valTxt = '抬 ' + Math.round(bv.up * 100) + '% · 压 ' + Math.round(bv.down * 100) + '%'; }
        else if (m.id === 'face.eyeL' || m.id === 'face.eyeR') { var gv = m.id === 'face.eyeL' ? S.face.gazeL : S.face.gazeR; valTxt = '注视 X ' + gv.x.toFixed(2) + ' · Y ' + gv.y.toFixed(2); }
        else {
          var shx = 0, shy = 0;
          if (m.id === 'body.root') { shx = S.body.root.tx - m.snapshot.body.root.tx; shy = S.body.root.ty - m.snapshot.body.root.ty; }
          else if (m.id === 'body.cog') { shx = S.body.cog.tx - m.snapshot.body.cog.tx; shy = S.body.cog.ty - m.snapshot.body.cog.ty; }
          else if (m.id === 'body.handR') { shx = S.body.handR.x - m.snapshot.body.handR.x; shy = S.body.handR.y - m.snapshot.body.handR.y; }
          else if (m.id === 'body.handL') { shx = S.body.handL.x - m.snapshot.body.handL.x; shy = S.body.handL.y - m.snapshot.body.handL.y; }
          else if (m.id === 'body.footR') { shx = S.body.footR.x - m.snapshot.body.footR.x; shy = S.body.footR.y - m.snapshot.body.footR.y; }
          else if (m.id === 'body.footL') { shx = S.body.footL.x - m.snapshot.body.footL.x; shy = S.body.footL.y - m.snapshot.body.footL.y; }
          valTxt = 'ΔX ' + fmtSigned(shx, 0) + ' · ΔY ' + fmtSigned(shy, 0);
        }
      } else {
        valTxt = '× ' + S.body.root.scale.toFixed(2);
      }
      var axisHtml = '';
      if (m.kind === 'rotate' || (m.kind === 'move' && m.id.indexOf('body.') === 0)) {
        axisHtml = '<span class="sep">|</span>' + ['X', 'Y', 'Z'].map(function (ax) {
          return '<span class="axis-chip ' + ax.toLowerCase() + (m.axis === ax ? ' on' : '') + '">' + ax + '</span>';
        }).join(' ');
      }
      var hint = '';
      if (m.kind === 'rotate') hint = '移动鼠标旋转 · ' + kbd('X') + kbd('Y') + kbd('Z') + ' 锁轴 · 数字输入精确角度 · ' + kbd('左键') + '/' + kbd('Enter') + ' 确认 · ' + kbd('右键') + '/' + kbd('Esc') + ' 取消';
      else if (m.kind === 'move') hint = '移动鼠标 · ' + (m.id.indexOf('body.') === 0 ? kbd('X') + kbd('Z') + ' 锁轴 · ' : '') + kbd('左键') + '/' + kbd('Enter') + ' 确认 · ' + kbd('右键') + '/' + kbd('Esc') + ' 取消';
      else hint = '移动鼠标缩放 · ' + kbd('左键') + '/' + kbd('Enter') + ' 确认 · ' + kbd('右键') + '/' + kbd('Esc') + ' 取消';
      statusbar.className = 'statusbar modal';
      statusbar.innerHTML = '<span class="lead">' + lead + '</span><span>' + esc(c.name) + '</span><span class="sep">|</span><span class="num">' + valTxt + '</span>' + axisHtml + '<span class="sep">|</span><span>' + hint + '</span>';
      return;
    }
    statusbar.className = 'statusbar';
    if (S.msg) {
      statusbar.innerHTML = '<span class="msg">' + esc(S.msg) + '</span>';
      return;
    }
    statusbar.innerHTML = '<span><b style="color:#cfd5df;font-weight:600">左键</b> 选中 / 直接拖拽控制器或 Gizmo</span><span class="sep">|</span><span>' + kbd('R') + ' 旋转 · ' + kbd('G') + ' 移动 · ' + kbd('S') + ' 缩放(root)</span><span class="sep">|</span><span>' + kbd('Alt+R/G/S') + ' 清除单个变换</span><span class="sep">|</span><span>' + kbd('1') + ' 全身 · ' + kbd('2') + ' 面部</span><span class="sep">|</span><span>点空白 / ' + kbd('Esc') + ' 取消选中</span>';
  }

  function updateStageMode() {
    if (!stage) return;
    if (S.view === 'face') stage.classList.add('face-mode'); else stage.classList.remove('face-mode');
    var seg = $('#viewSeg');
    if (seg) {
      Array.prototype.forEach.call(seg.querySelectorAll('button'), function (b) {
        if (b.getAttribute('data-view') === S.view) b.classList.add('on'); else b.classList.remove('on');
      });
    }
    var bv = $('#badgeView');
    if (bv) bv.textContent = S.view === 'face' ? '· 面部特写' : '· 全身视图';
    var cb = $('#chkBones'); if (cb) cb.checked = S.showBones;
    var cl = $('#chkLabels'); if (cl) cl.checked = S.showLabels;
  }

  // ---------------- 主渲染 ----------------
  function render() {
    var P = computePose();
    P.widgets = computeWidgets(P);
    lastPose = P;
    if (cvBody) drawBodyCanvas(P);
    if (cvFace) drawFaceCanvas();
    if (svgBody) svgBody.innerHTML = overlayBodyHTML(P);
    if (svgFace) svgFace.innerHTML = overlayFaceHTML();
    renderList();
    renderDetail();
    updateStageMode();
    renderStatus();
  }

  // ---------------- 尺寸自适应 ----------------
  function fitStage() {
    var vp = $('#viewport'); if (!vp || !stage) return;
    var w = vp.clientWidth - 20, h = vp.clientHeight - 26;
    var size = Math.max(200, Math.min(w, h));
    stage.style.width = size + 'px';
    stage.style.height = size + 'px';
  }

  // ---------------- 交互 ----------------
  function eventPoint(view, e) {
    var svg = view === 'body' ? svgBody : svgFace;
    var rect = svg.getBoundingClientRect();
    var size = view === 'body' ? 640 : 1024;
    return [(e.clientX - rect.left) / rect.width * size, (e.clientY - rect.top) / rect.height * size];
  }

  function onSvgPointerDown(view, e) {
    if (S.view !== view) return;
    var pt = eventPoint(view, e);
    S.lastMouse[view] = pt;
    if (e.button === 2) return;
    if (e.button !== 0) return;
    if (S.modal) { confirmModal(); e.preventDefault(); return; }
    var t = e.target;
    var gz = (t && t.closest) ? t.closest('[data-gizmo]') : null;
    if (gz) {
      var selId = S.selected;
      if (!selId) return;
      var gtype = gz.getAttribute('data-gizmo');
      var axis = gz.getAttribute('data-axis');
      if (gtype === 'rot') startModal('rotate', selId, { ringDrag: true, axis: axis, startMouse: pt, pivot: widgetPos(selId), pressDriven: true });
      else startModal('move', selId, { axis: axis, startMouse: pt, pressDriven: true });
      render();
      e.preventDefault();
      return;
    }
    var cg = (t && t.closest) ? t.closest('[data-ctrl]') : null;
    if (cg) {
      var id = cg.getAttribute('data-ctrl');
      S.selected = id;
      S.press = { id: id, view: view, startMouse: pt, moved: false };
      render();
      e.preventDefault();
      return;
    }
    S.selected = null;
    render();
  }

  function onPointerMove(e) {
    var view = S.view;
    var svg = view === 'body' ? svgBody : svgFace;
    if (!svg) return;
    var rect = svg.getBoundingClientRect();
    if (rect.width <= 0) return;
    var inside = e.clientX >= rect.left && e.clientX <= rect.right && e.clientY >= rect.top && e.clientY <= rect.bottom;
    var size = view === 'body' ? 640 : 1024;
    var pt = inside ? [(e.clientX - rect.left) / rect.width * size, (e.clientY - rect.top) / rect.height * size] : null;
    if (pt) S.lastMouse[view] = pt;
    if (S.modal) {
      updateModal(pt || S.lastMouse[view]);
      render();
      return;
    }
    if (S.press && pt) {
      var dx = pt[0] - S.press.startMouse[0], dy = pt[1] - S.press.startMouse[1];
      if (Math.hypot(dx, dy) > 4) {
        var c = CTRL_BY_ID[S.press.id];
        if (c) {
          if (c.kind === 'rotate') startModal('rotate', c.id, { startMouse: S.press.startMouse, pivot: widgetPos(c.id), pressDriven: true });
          else startModal('move', c.id, { startMouse: S.press.startMouse, pressDriven: true });
          updateModal(pt);
          render();
        }
        S.press = null;
      }
      return;
    }
    var hov = null;
    var el = document.elementFromPoint(e.clientX, e.clientY);
    if (el && el.closest) {
      var cg = el.closest('[data-ctrl]');
      if (cg && svg.contains(cg)) hov = cg.getAttribute('data-ctrl');
    }
    if (hov !== S.hover) { S.hover = hov; render(); }
  }

  function onPointerUp(e) {
    if (e.button !== undefined && e.button !== 0) return;
    if (S.modal && S.modal.pressDriven) { confirmModal(); }
    S.press = null;
  }

  function onKeyDown(e) {
    var k = (e.key || '').toLowerCase();
    if (S.modal) {
      var m = S.modal;
      if (k === 'escape') { e.preventDefault(); cancelModal(); return; }
      if (k === 'enter') { e.preventDefault(); confirmModal(); return; }
      if (k === 'x' || k === 'y' || k === 'z') {
        e.preventDefault();
        var ax = k.toUpperCase();
        m.axis = (m.axis === ax) ? null : ax;
        if (m.id.indexOf('face.') === 0) m.axis = null;
        updateModal(S.lastMouse[S.view]);
        render();
        return;
      }
      if (m.kind === 'rotate' && (k === '-' || k === '.' || (k >= '0' && k <= '9'))) {
        e.preventDefault();
        if (m.numBuf.length < 8) { m.numBuf += k; updateModal(S.lastMouse[S.view]); render(); }
        return;
      }
      if (m.kind === 'rotate' && k === 'backspace') {
        e.preventDefault();
        m.numBuf = m.numBuf.slice(0, -1);
        updateModal(S.lastMouse[S.view]); render();
        return;
      }
      return;
    }
    if (e.ctrlKey || e.metaKey) return;
    if (e.altKey) {
      if (k === 'a') { e.preventDefault(); S.selected = null; render(); return; }
      if (k === 'r' || k === 'g' || k === 's') {
        if (!S.selected) return;
        e.preventDefault();
        resetSelected(k);
        return;
      }
      return;
    }
    if (k === 'r' || k === 'g' || k === 's') {
      e.preventDefault();
      if (!S.selected) { flash('先用左键选中一个控制器'); return; }
      var c = CTRL_BY_ID[S.selected];
      if (k === 'r') {
        if (!supportsRotate(c)) { flash(c.name + ' 不支持旋转'); return; }
        startModal('rotate', c.id, {}); render();
      } else if (k === 'g') {
        if (!supportsMove(c)) { flash(c.name + ' 不支持移动'); return; }
        startModal('move', c.id, {}); render();
      } else {
        if (!supportsScale(c)) { flash('示例中缩放仅支持 root（真实实现按姿态骨缩放）'); return; }
        startModal('scale', c.id, {}); render();
      }
      return;
    }
    if (k === 'escape') { S.selected = null; render(); return; }
    if (k === '1') { switchView('body'); return; }
    if (k === '2') { switchView('face'); return; }
  }

  // ---------------- 启动 ----------------
  function applyQuery() {
    var q = {};
    var s = location.search.replace(/^\?/, '');
    if (!s) return;
    s.split('&').forEach(function (kv) {
      if (!kv) return;
      var i = kv.indexOf('=');
      var key = decodeURIComponent(i >= 0 ? kv.slice(0, i) : kv);
      q[key] = decodeURIComponent(i >= 0 ? kv.slice(i + 1) : '');
    });
    function num(v) { var x = parseFloat(v); return isNaN(x) ? 0 : x; }
    if (q.view === 'face' || q.view === 'body') S.view = q.view;
    if (q.bones === '1') S.showBones = true;
    if (q.labels === '0') S.showLabels = false;
    ['spine1', 'spine2', 'chest', 'head'].forEach(function (k) { if (q[k] !== undefined) S.body[k] = num(q[k]); });
    ['handR', 'handL', 'footR', 'footL'].forEach(function (k) {
      if (q[k] !== undefined) { var a = q[k].split(/[:~,]/); S.body[k].x = num(a[0]); S.body[k].y = num(a[1]); }
    });
    if (q.handRotR !== undefined) S.body.handR.rot = num(q.handRotR);
    if (q.handRotL !== undefined) S.body.handL.rot = num(q.handRotL);
    if (q.footRotR !== undefined) S.body.footR.rot = num(q.footRotR);
    if (q.footRotL !== undefined) S.body.footL.rot = num(q.footRotL);
    if (q.rootX !== undefined) S.body.root.tx = num(q.rootX);
    if (q.rootY !== undefined) S.body.root.ty = num(q.rootY);
    if (q.rootRot !== undefined) S.body.root.rot = num(q.rootRot);
    if (q.rootScale !== undefined) S.body.root.scale = clamp(num(q.rootScale), 0.55, 1.4);
    if (q.cogX !== undefined) S.body.cog.tx = num(q.cogX);
    if (q.cogY !== undefined) S.body.cog.ty = num(q.cogY);
    if (q.cogRot !== undefined) S.body.cog.rot = num(q.cogRot);
    if (q.jaw !== undefined) S.face.jaw = clamp(num(q.jaw), 0, 1);
    if (q.blinkL !== undefined) S.face.blinkL = clamp(num(q.blinkL), 0, 1);
    if (q.blinkR !== undefined) S.face.blinkR = clamp(num(q.blinkR), 0, 1);
    if (q.browL_up !== undefined) S.face.browL.up = clamp(num(q.browL_up), 0, 1);
    if (q.browL_down !== undefined) S.face.browL.down = clamp(num(q.browL_down), 0, 1);
    if (q.browR_up !== undefined) S.face.browR.up = clamp(num(q.browR_up), 0, 1);
    if (q.browR_down !== undefined) S.face.browR.down = clamp(num(q.browR_down), 0, 1);
    if (q.gazeL !== undefined) { var g = q.gazeL.split(/[:~,]/); S.face.gazeL.x = clamp(num(g[0]), -1, 1); S.face.gazeL.y = clamp(num(g[1]), -1, 1); }
    if (q.gazeR !== undefined) { var g2 = q.gazeR.split(/[:~,]/); S.face.gazeR.x = clamp(num(g2[0]), -1, 1); S.face.gazeR.y = clamp(num(g2[1]), -1, 1); }
    if (q.sel && CTRL_BY_ID[q.sel]) { S.selected = q.sel; S.view = CTRL_BY_ID[q.sel].view; }
  }

  function init() {
    stage = $('#stage'); cvBody = $('#cvBody'); cvFace = $('#cvFace');
    svgBody = $('#svgBody'); svgFace = $('#svgFace'); ctrlList = $('#ctrlList'); statusbar = $('#statusbar');
    applyQuery();
    fitStage();
    render();
    window.addEventListener('resize', function () { fitStage(); });

    $('#viewSeg').addEventListener('click', function (e) {
      var b = e.target.closest ? e.target.closest('button[data-view]') : null;
      if (b) switchView(b.getAttribute('data-view'));
    });
    $('#chkBones').addEventListener('change', function (e) { S.showBones = e.target.checked; render(); });
    $('#chkLabels').addEventListener('change', function (e) { S.showLabels = e.target.checked; render(); });
    $('#btnResetAll').addEventListener('click', function () { resetAll(); });
    ctrlList.addEventListener('click', function (e) {
      var row = e.target.closest ? e.target.closest('[data-ctrl-row]') : null;
      if (row) selectController(row.getAttribute('data-ctrl-row'));
    });
    svgBody.addEventListener('pointerdown', function (e) { onSvgPointerDown('body', e); });
    svgFace.addEventListener('pointerdown', function (e) { onSvgPointerDown('face', e); });
    function onCtx(e) { e.preventDefault(); if (S.modal) cancelModal(); }
    svgBody.addEventListener('contextmenu', onCtx);
    svgFace.addEventListener('contextmenu', onCtx);
    window.addEventListener('pointermove', onPointerMove);
    window.addEventListener('pointerup', onPointerUp);
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('blur', function () { if (S.modal) cancelModal(); });
  }

  function loadAll(cb) {
    var pairs = [];
    BODY_IMG.forEach(function (k) { pairs.push(['body_' + k + '.png', k]); });
    FACE_IMG.forEach(function (k) { pairs.push([k + '.png', k]); });
    var left = pairs.length;
    pairs.forEach(function (p) {
      var img = new Image();
      img.onload = img.onerror = function () { left--; if (left === 0) cb(); };
      img.src = ASSET + p[0];
      IM[p[1]] = img;
    });
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', function () { loadAll(init); });
  else loadAll(init);

  // 暴露给调试 / 截图脚本
  window.__ctrlDemo = {
    get state() { return S; },
    render: render,
    select: function (id) { selectController(id); },
    view: switchView
  };
})();
