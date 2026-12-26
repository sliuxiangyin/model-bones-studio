/* FaceIt 面部制作 UI 原型 · 共享交互（无外部依赖，仅原型使用）
   界面壳严格对齐当前 Studio：menubar / topbar / viewport / rail / 标注抽屉 / 检查器 / 状态栏 */
(function () {
  "use strict";

  /* ───────── 图标 ───────── */
  const ICONS = {
    chevronDown: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 6l4 4 4-4"/></svg>',
    chevronRight: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4l4 4-4 4"/></svg>',
    chevronLeft: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M10 4L6 8l4 4"/></svg>',
    lock: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4"><rect x="3.5" y="7" width="9" height="6" rx="1.5"/><path d="M5.5 7V5a2.5 2.5 0 015 0v2"/></svg>',
    sun: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><circle cx="8" cy="8" r="2.6"/><path d="M8 1.5v1.6M8 12.9v1.6M1.5 8h1.6M12.9 8h1.6M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1"/></svg>',
    layers: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"><path d="M8 2l6 3-6 3-6-3 6-3z"/><path d="M2 8l6 3 6-3"/><path d="M2 11l6 3 6-3"/></svg>',
    search: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><circle cx="7" cy="7" r="4"/><path d="M10.2 10.2L13.5 13.5"/></svg>',
    eye: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"><path d="M1.5 8S4 4 8 4s6.5 4 6.5 4-2.5 4-6.5 4S1.5 8 1.5 8z"/><circle cx="8" cy="8" r="1.7"/></svg>',
    eyeOff: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"><path d="M1.5 8S4 4 8 4s6.5 4 6.5 4-2.5 4-6.5 4S1.5 8 1.5 8z"/><circle cx="8" cy="8" r="1.7"/><path d="M2.5 2.5l11 11" stroke-linecap="round"/></svg>',
    crosshair: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4"><circle cx="8" cy="8" r="5.2"/><path d="M8 1.2v3M8 11.8v3M1.2 8h3M11.8 8h3" stroke-linecap="round"/></svg>',
    sliders: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"><path d="M2 4.5h8M12 4.5h2M2 11.5h2M6 11.5h8"/><circle cx="11" cy="4.5" r="1.4"/><circle cx="5" cy="11.5" r="1.4"/></svg>',
    play: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M5 3.2l8 4.8-8 4.8z"/></svg>',
    pause: '<svg viewBox="0 0 16 16" fill="currentColor"><rect x="4.5" y="3" width="2.6" height="10" rx=".6"/><rect x="9" y="3" width="2.6" height="10" rx=".6"/></svg>',
    prev: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M4 3h1.6v10H4z"/><path d="M13 3L6 8l7 5z"/></svg>',
    next: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M10.4 3H12v10h-1.6z"/><path d="M3 3l7 5-7 5z"/></svg>',
    stepBack: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M8 3L3 8l5 5z"/></svg>',
    stepAhead: '<svg viewBox="0 0 16 16" fill="currentColor"><path d="M8 3l5 5-5 5z"/></svg>',
    plus: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg>',
    minus: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M3 8h10"/></svg>'
  };

  function ic(name, cls) {
    return '<span class="icon' + (cls ? " " + cls : "") + '" data-icon="' + name + '"></span>';
  }
  function chev(name) { return '<span class="chev">' + ic(name) + "</span>"; }

  function hydrate(scope) {
    (scope || document).querySelectorAll("[data-icon]").forEach(function (el) {
      if (el.getAttribute("data-icon-done") === "1") return;
      el.innerHTML = ICONS[el.getAttribute("data-icon")] || "";
      el.setAttribute("data-icon-done", "1");
    });
  }
  function swapIcon(el, name) {
    el.setAttribute("data-icon", name);
    el.setAttribute("data-icon-done", "0");
    hydrate(el);
  }

  /* ───────── 经典动作集（真实预设名，来自 assets/faceit/*.face） ───────── */
  const SETS = {
    Arkit: {
      label: "ARKit",
      names: ["eyeBlinkLeft", "eyeLookDownLeft", "eyeLookInLeft", "eyeLookOutLeft", "eyeLookUpLeft", "eyeSquintLeft", "eyeWideLeft", "eyeBlinkRight", "eyeLookDownRight", "eyeLookInRight", "eyeLookOutRight", "eyeLookUpRight", "eyeSquintRight", "eyeWideRight", "jawForward", "jawLeft", "jawRight", "jawOpen", "mouthClose", "mouthFunnel", "mouthPucker", "mouthRight", "mouthLeft", "mouthSmileLeft", "mouthSmileRight", "mouthFrownRight", "mouthFrownLeft", "mouthDimpleLeft", "mouthDimpleRight", "mouthStretchLeft", "mouthStretchRight", "mouthRollLower", "mouthRollUpper", "mouthShrugLower", "mouthShrugUpper", "mouthPressLeft", "mouthPressRight", "mouthLowerDownLeft", "mouthLowerDownRight", "mouthUpperUpLeft", "mouthUpperUpRight", "browDownLeft", "browDownRight", "browInnerUp", "browOuterUpLeft", "browOuterUpRight", "cheekPuff", "cheekSquintLeft", "cheekSquintRight", "noseSneerLeft", "noseSneerRight", "tongueOut"]
    },
    Audio2Face: {
      label: "Audio2Face",
      names: ["browLowerL", "browLowerR", "innerBrowRaiserL", "innerBrowRaiserR", "outerBrowRaiserL", "outerBrowRaiserR", "eyesLookLeft", "eyesLookRight", "eyesLookUp", "eyesLookDown", "eyesCloseL", "eyesCloseR", "eyesUpperLidRaiserL", "eyesUpperLidRaiserR", "squintL", "squintR", "cheekRaiserL", "cheekRaiserR", "cheekPuffL", "cheekPuffR", "noseWrinklerL", "noseWrinklerR", "jawDrop", "jawDropLipTowards", "jawThrust", "jawSlideLeft", "jawSlideRight", "mouthSlideLeft", "mouthSlideRight", "dimplerL", "dimplerR", "lipCornerPullerL", "lipCornerPullerR", "lipCornerDepressorL", "lipCornerDepressorR", "lipStretcherL", "lipStretcherR", "upperLipRaiserL", "upperLipRaiserR", "lowerLipDepressorL", "lowerLipDepressorR", "chinRaiser", "lipPressor", "pucker", "funneler", "lipSuck"]
    },
    Phoneme: {
      label: "音素",
      names: ["aa_ah_ax_01", "aa_02", "ao_03", "ey_eh_uh_04", "er_05", "y_iy_ih_ix_06", "w_uw_07", "ow_08", "aw_09", "oy_10", "ay_11", "h_12", "r_13", "l_14", "s_z_15", "sh_ch_jh_zh_16", "th_dh_17", "f_v_18", "d_t_n_19", "k_g_ng_20", "p_b_m_21"]
    },
    Tongue: {
      label: "舌部",
      names: ["tongueOut", "tongueUp", "tongueBack", "tongueTwistLeft", "tongueTwistRight", "tongueLeft", "tongueRight", "tongueWide", "tongueThin", "tongueCurlUp", "tongueCurlDown"]
    }
  };

  const CN = {
    jawOpen: "张嘴", jawForward: "下颌前伸", jawLeft: "下颌左移", jawRight: "下颌右移", mouthClose: "闭嘴",
    mouthFunnel: "漏斗嘴", mouthPucker: "嘟嘴", mouthSmileLeft: "左嘴角上扬", mouthSmileRight: "右嘴角上扬",
    mouthFrownLeft: "左嘴角下撇", mouthFrownRight: "右嘴角下撇", eyeBlinkLeft: "左眼闭", eyeBlinkRight: "右眼闭",
    eyeWideLeft: "左眼睁大", eyeWideRight: "右眼睁大", eyeSquintLeft: "左眼眯", eyeSquintRight: "右眼眯",
    browInnerUp: "内眉上扬", browDownLeft: "左眉下压", browDownRight: "右眉下压", cheekPuff: "鼓腮",
    noseSneerLeft: "左侧皱鼻", noseSneerRight: "右侧皱鼻", tongueOut: "伸舌", mouthPressLeft: "左唇压紧",
    mouthPressRight: "右唇压紧", mouthLowerDownLeft: "左下唇下拉", mouthLowerDownRight: "右下唇下拉",
    mouthUpperUpLeft: "左上唇上提", mouthUpperUpRight: "右上唇上提"
  };

  function exprCategory(n) {
    if (/^(eyeLook|eyeBlink|eyeSquint|eyeWide|eyes)/.test(n)) return "eyes";
    if (/brow/.test(n)) return "brow";
    if (/jaw|chin/.test(n)) return "jaw";
    if (/mouth|lip|pucker|funneler|dimpler/.test(n)) return "mouth";
    if (/cheek/.test(n)) return "cheek";
    if (/nose/.test(n)) return "nose";
    if (/^tongue/.test(n)) return "tongue";
    return "";
  }
  const CATS = [["all", "全部"], ["eyes", "眼睛"], ["brow", "眉毛"], ["mouth", "嘴部"], ["jaw", "下颌"], ["cheek", "脸颊"], ["nose", "鼻部"], ["tongue", "舌部"]];

  /* ───────── 状态 ───────── */
  const S = {
    root: null,
    drawer: null,
    tab: "rig",
    insTab: "object",
    exprSet: "Arkit",
    exprCat: "all",
    exprFilter: "",
    exprName: "",
    exprVal: 0.65,
    combo: [{ name: "jawOpen", value: 0.35, on: true }, { name: "mouthSmileLeft", value: 0.2, on: true }, { name: "eyeBlinkLeft", value: 0.15, on: true }],
    shapeFilter: "",
    shapeName: "jawOpen",
    shapeVals: { jawOpen: 0.35, mouthSmileLeft: 0.2, eyeBlinkLeft: 0.15 },
    shapeSet: "Arkit",
    bottom: null,
    frame: 7,
    playing: null,
    ctrl: {
      jawOpen: 0.35, smileL: 0, smileR: 0, browL: 0,
      targetX: 0.78, targetY: 0.3, tracking: 0.5, autoClose: 0.8,
      pucker: 0.5, funnel: 0.5, tongue: 0.5, cheek: 0.5
    },
    selectedCtrl: "jaw",
    mirrored: false,
    brush: false,
    lastToastTimer: null
  };

  function q(sel) { return S.root ? S.root.querySelector(sel) : document.querySelector(sel); }
  function qa(sel) { return S.root ? Array.from(S.root.querySelectorAll(sel)) : []; }

  function toast(text) {
    var box = q(".toast");
    if (!box) return;
    box.textContent = text;
    box.classList.add("show");
    clearTimeout(S.lastToastTimer);
    S.lastToastTimer = setTimeout(function () { box.classList.remove("show"); }, 2400);
  }

  /* ───────── 界面壳（严格对齐当前 Studio） ───────── */
  function menubarHTML() {
    return '<div class="menubar">' +
      '<span class="brand">Model Bones Studio</span>' +
      '<span class="menus"><span>File</span><span>Edit</span><span>View</span><span>Rig</span><span>Help</span></span>' +
      '<span class="spacer"></span><span class="kit">GPUI Kit + WGPU GLB viewport</span></div>';
  }

  function topbarHTML() {
    return '<div class="topbar">' +
      '<div class="tb-left">' +
      '<button class="chip" data-toast="模型选择（当前 role-1_export.glb）"><span class="label">role-1_export.glb</span>' + chev("chevronDown") + '</button>' +
      '<button class="chip mode" data-toast="当前模式：标注模式"><span class="label">标注模式</span>' + chev("chevronDown") + '</button>' +
      '</div>' +
      '<div class="tb-right">' +
      '<span class="vsep"></span>' +
      '<button class="tool-toggle on" data-toast="固定视角已开启">' + ic("lock") + '固定视角</button>' +
      '<button class="light-btn" data-toast="光照：标准光照">' + ic("sun") + '标准光照</button>' +
      '<button class="tool-toggle accent" data-toast="分区显示已开启">' + ic("layers") + '分区</button>' +
      '<span class="pipeline">GLB mesh → WGPU → GPU overlay + FXAA → swapchain</span>' +
      '</div></div>';
  }

  function gizmoHTML() {
    return '<svg class="view-gizmo" viewBox="0 0 64 64" aria-hidden="true">' +
      '<circle cx="32" cy="32" r="27" fill="rgba(30,33,39,0.72)" stroke="#3a3e48"/>' +
      '<line x1="32" y1="32" x2="55" y2="32" stroke="#e06a6a" stroke-width="1.6"/>' +
      '<line x1="32" y1="32" x2="32" y2="9" stroke="#4fb67a" stroke-width="1.6"/>' +
      '<line x1="32" y1="32" x2="15" y2="45" stroke="#4f8ff7" stroke-width="1.6"/>' +
      '<circle cx="32" cy="32" r="2.6" fill="#e6e8ec"/>' +
      '<text x="54" y="29" fill="#e06a6a" font-size="7" font-family="monospace">X</text>' +
      '<text x="28" y="9" fill="#4fb67a" font-size="7" font-family="monospace">Y</text>' +
      '<text x="8" y="49" fill="#4f8ff7" font-size="7" font-family="monospace">Z</text>' +
      '</svg>';
  }

  function railHTML() {
    return '<div class="rail" data-rail-bar>' +
      '<button class="rail-btn" data-rail="annotation" title="标注" aria-label="标注">' + ic("crosshair") + '</button>' +
      '<button class="rail-btn" data-rail="preview" title="面部预览" aria-label="面部预览">' + ic("eye") + '</button>' +
      '<div class="rail-sep"></div>' +
      '<button class="rail-btn" data-rail="correction" title="校正" aria-label="校正">' + ic("sliders") + '</button>' +
      '</div>';
  }

  /* 标注抽屉（已移除面部预览内容，保留识别 / 绑定检查 / 自动绑定） */
  function annotationDrawerHTML() {
    var groups = [
      { key: "body", label: "主体", count: "1 项", parts: [["头部主网格", "Body"]] },
      { key: "eyes", label: "眼球", count: "1 项", parts: [["HG_Eyes · 左右眼球", "Eyeball"]] },
      { key: "teeth", label: "牙齿", count: "2 项", parts: [["HG_TeethLower · 下牙", "Teeth"], ["HG_TeethUpper · 上牙", "Teeth"]] },
      { key: "tongue", label: "舌头", count: "1 项", parts: [["舌 · 舌体", "Tongue"]] }
    ];
    var gHTML = groups.map(function (g) {
      var parts = g.parts.map(function (p) {
        return '<div class="part-row"><span class="p-name">' + p[0] + '</span><span class="p-kind">' + p[1] + '</span>' +
          '<button class="eye-btn" data-eye title="显示/隐藏">' + ic("eye") + '</button></div>';
      }).join("");
      return '<div><div class="group-row" data-group="' + g.key + '">' +
        '<span class="chev" data-chev>' + ic("chevronRight") + '</span>' +
        '<span class="g-label">' + g.label + '</span>' +
        '<span class="g-count">' + g.count + '</span>' +
        '<button class="eye-btn" data-eye title="显示/隐藏">' + ic("eye") + '</button></div>' +
        '<div class="group-children" data-children="' + g.key + '" hidden>' + parts + '</div></div>';
    }).join("");

    return '<div class="drawer" data-drawer="annotation" hidden>' +
      '<div class="drawer-head"><span class="drawer-title">标注</span><span class="spacer"></span>' +
      '<button class="drawer-close" data-close-drawer title="收起标注，保留草稿">×</button></div>' +
      '<div class="drawer-body">' +
        '<div class="section">' +
          '<div class="section-head"><span class="section-title">自动识别</span><span class="section-hint">显示标注</span></div>' +
          '<div class="btn-row">' +
            '<button class="btn" data-toast="按已保存标注重算骨架与权重">重算骨架与权重</button>' +
            '<button class="btn" data-toast="仅识别缺失分组，保留手工待补点">仅识别缺失</button>' +
          '</div>' +
          '<div class="detect-row"><button class="btn xs" data-toast="自动识别（身体）">身体</button><span class="status">已识别</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
          '<div class="detect-row"><button class="btn xs" data-toast="自动识别（面部）">面部</button><span class="status">74 点</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
          '<div class="detect-row"><button class="btn xs" data-toast="自动识别（手指）">手指</button><span class="status">已识别' + chev("chevronRight") + '</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
        '</div>' +
        '<div class="section">' +
          '<div class="check-title">指骨绑定检查</div>' +
          '<div class="check-line"><span>左手 · 15/15 根指骨有效权重</span><span class="spacer"></span><button class="drawer-link" data-toast="定位左手">定位</button></div>' +
          '<div class="check-line"><span>右手 · 15/15 根指骨有效权重</span><span class="spacer"></span><button class="drawer-link" data-toast="定位右手">定位</button></div>' +
        '</div>' +
        '<div class="section">' +
          '<div class="section-head"><span class="section-title">自动绑定</span><span class="section-hint">部件指定</span></div>' +
          gHTML +
        '</div>' +
      '</div>' +
      '<div class="drawer-foot"><button class="foot-btn" data-close-drawer>取消</button>' +
      '<button class="foot-btn save" data-toast="标注已保存">保存</button></div>' +
      '</div>';
  }

  /* 校正抽屉（现有能力的最小复刻，供 rail 第三图标使用） */
  function correctionDrawerHTML() {
    function toggle(label, on) {
      return '<div class="value-row"><span class="v-label">' + label + '</span>' +
        '<button class="btn xs ' + (on ? "on-toggle" : "") + '" data-toggle-btn>' + (on ? "开启" : "关闭") + '</button></div>';
    }
    return '<div class="drawer" data-drawer="correction" hidden>' +
      '<div class="drawer-head"><span class="drawer-title">校正</span><span class="spacer"></span>' +
      '<button class="drawer-close" data-close-drawer title="收起校正，保留草稿">×</button></div>' +
      '<div class="drawer-body">' +
        '<div class="section"><div class="section-title">校正范围</div>' +
          toggle("身体", true) + toggle("面部", true) + toggle("手指", true) +
          '<div class="heading" style="padding-top:8px">校正选项</div>' +
          toggle("保留手动点", true) + toggle("拖动辅助", false) +
          '<div class="btn-row"><button class="btn block" data-toast="检测完成：未发现异常">检测异常</button>' +
          '<button class="btn block" data-toast="已应用自动校正（仅草稿，保存后生效）">自动校正</button></div>' +
          '<div class="note">检测不修改点位。自动校正仅更新草稿，保存后生效。</div>' +
        '</div>' +
      '</div>' +
      '<div class="drawer-foot"><button class="foot-btn" data-close-drawer>取消</button>' +
      '<button class="foot-btn save" data-toast="校正草稿已保存">保存</button></div></div>';
  }

  /* 面部预览抽屉：四个 Tab */
  function previewDrawerHTML() {
    return '<div class="drawer" data-drawer="preview" hidden>' +
      '<div class="drawer-head"><span class="drawer-title">面部预览</span><span class="spacer"></span>' +
      '<button class="drawer-close" data-close-drawer title="收起面部预览，保留状态">×</button></div>' +
      '<div class="preview-tabs">' +
        '<button class="ptab" data-ptab="rig">骨架</button>' +
        '<button class="ptab" data-ptab="expr">表情</button>' +
        '<button class="ptab" data-ptab="ctrl">控制器</button>' +
        '<button class="ptab" data-ptab="shape">形态键</button>' +
      '</div>' +
      '<div class="drawer-body">' +
        '<div class="preview-pane" data-pane="rig" hidden>' + rigPaneHTML() + '</div>' +
        '<div class="preview-pane" data-pane="expr" hidden>' + exprPaneHTML() + '</div>' +
        '<div class="preview-pane" data-pane="ctrl" hidden>' + ctrlPaneHTML() + '</div>' +
        '<div class="preview-pane" data-pane="shape" hidden>' + shapePaneHTML() + '</div>' +
      '</div>' +
      '<div class="drawer-foot">' +
        '<button class="foot-btn" data-reset-neutral>恢复中性</button>' +
        '<button class="foot-btn save" data-toast="已保存当前形态键几何">保存</button>' +
      '</div></div>';
  }

  function rigPaneHTML() {
    return '<div class="section">' +
        '<div class="section-head"><span class="section-title">面部骨架</span><span class="section-hint">仅显示变形骨</span></div>' +
        '<div class="btn-row">' +
          '<button class="btn primary" data-toast="已按当前标注生成面部骨架">生成面部骨架</button>' +
          '<button class="btn" data-toast="已重新生成面部骨架">重新生成</button>' +
        '</div>' +
        '<div class="btn-row">' +
          '<button class="btn on-toggle" data-toggle-btn>显示骨骼</button>' +
          '<button class="btn" data-toast="已切换骨骼分类显示">骨骼分类</button>' +
        '</div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">骨架结构</span><span class="section-hint">199 骨</span></div>' +
        '<div class="group-row" data-group="deform" data-static><span class="chev" data-chev>' + ic("chevronRight") + '</span><span class="g-label">变形骨</span><span class="g-count">83</span></div>' +
        '<div class="group-row" data-group="ctrl" data-static><span class="chev" data-chev>' + ic("chevronRight") + '</span><span class="g-label">控制与机制骨</span><span class="g-count">116</span></div>' +
        '<div class="note">当前为经典模板拟合结果；不修改身体 60 骨契约。</div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">自动绑定</span><span class="section-hint">Bone Heat / Smart Bind</span></div>' +
        '<button class="btn block primary" data-toast="已开始自动绑定（Bone Heat / Smart Bind）">自动绑定 · 计算权重</button>' +
        '<div class="btn-row">' +
          '<button class="btn" data-toast="已重新绑定面部骨架">重新绑定</button>' +
          '<button class="btn" data-toast="已解除面部绑定（不修改原始 GLB）">解除绑定</button>' +
        '</div>' +
        '<div class="check-line"><span class="ok">●</span><span>权重检查 · 通过</span><span class="spacer"></span><span class="note">阈值 1e-5</span></div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">部件状态</span><span class="section-hint">4 类</span></div>' +
        '<div class="check-line"><span>主体头部</span><span class="spacer"></span><span class="note">已绑定</span></div>' +
        '<div class="check-line"><span>左右眼球</span><span class="spacer"></span><span class="note">已绑定</span></div>' +
        '<div class="check-line"><span>上牙 / 下牙</span><span class="spacer"></span><span class="note">已绑定</span></div>' +
        '<div class="check-line"><span>舌头</span><span class="spacer"></span><span class="note">已绑定</span></div>' +
      '</div>';
  }

  function exprListHTML() {
    var set = SETS[S.exprSet];
    var names = set.names.filter(function (n) {
      if (S.exprCat !== "all" && exprCategory(n) !== S.exprCat) return false;
      if (S.exprFilter && n.toLowerCase().indexOf(S.exprFilter.toLowerCase()) < 0 && (CN[n] || "").indexOf(S.exprFilter) < 0) return false;
      return true;
    });
    if (!names.length) return '<div class="list-empty">未找到匹配的表情（共 ' + set.names.length + ' 项）</div>';
    return names.map(function (n) {
      var item = S.combo.find(function (c) { return c.name === n && c.on; });
      var v = item ? item.value : 0;
      var isCurrent = S.exprName === n;
      return '<div class="list-row' + (isCurrent ? " on" : "") + '" data-expr="' + n + '">' +
        '<span class="l-name">' + n + '</span>' +
        (CN[n] ? '<span class="l-cn">' + CN[n] + '</span>' : "") +
        '<span class="l-val' + (v > 0 ? " on" : "") + '">' + Math.round(v * 100) + '%</span></div>';
    }).join("");
  }

  function comboListHTML() {
    return S.combo.map(function (c) {
      return '<div class="list-row' + (c.on ? " on" : "") + '" data-combo="' + c.name + '">' +
        '<span class="l-name">' + c.name + '</span>' +
        (CN[c.name] ? '<span class="l-cn">' + CN[c.name] + '</span>' : "") +
        '<span class="l-val on">' + Math.round(c.value * 100) + '%</span></div>';
    }).join("") || '<div class="list-empty">当前没有叠加表情，点击上方表情列表预览。</div>';
  }

  function exprPaneHTML() {
    var chips = Object.keys(SETS).map(function (k) {
      return '<button class="chip-tab' + (S.exprSet === k ? " on" : "") + '" data-exprset="' + k + '">' +
        SETS[k].label + ' <span class="cnt">' + SETS[k].names.length + '</span></button>';
    }).join("");
    var cats = CATS.map(function (c) {
      return '<button class="chip-tab' + (S.exprCat === c[0] ? " on" : "") + '" data-exprcat="' + c[0] + '">' + c[1] + '</button>';
    }).join("");
    return '<div class="section">' +
        '<div class="section-head"><span class="section-title">表情库</span><span class="section-hint" data-expr-hint>' + SETS[S.exprSet].label + ' · ' + SETS[S.exprSet].names.length + ' 项</span></div>' +
        '<div class="chip-row">' + chips + '</div>' +
        '<div class="search">' + ic("search") + '<input data-filter="expr" placeholder="搜索表情（jawOpen、笑、眨眼）" value="' + S.exprFilter + '"></div>' +
        '<div class="chip-row">' + cats + '</div>' +
        '<div class="list" data-exprlist>' + exprListHTML() + '</div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="range-head"><span data-expr-current>' + (S.exprName ? "当前表情 · " + S.exprName : "当前表情 · 未选择") + '</span><span class="rng" data-expr-readout>' + Math.round(S.exprVal * 100) + '%</span></div>' +
        '<div class="axis" data-axis="expr"><div class="fill"></div></div>' +
        '<div class="value-row"><span class="v-label">表情强度</span>' +
          '<button class="mini-btn" data-expr-step="-0.1">−</button>' +
          '<span class="v-num" data-expr-readout2>' + Math.round(S.exprVal * 100) + '%</span>' +
          '<button class="mini-btn" data-expr-step="0.1">+</button></div>' +
        '<div class="btn-row">' +
          '<button class="btn" data-mirror>左右镜像</button>' +
          '<button class="btn" data-toast="已开启组合编辑：可叠加多个表情">组合表情</button>' +
          '<button class="btn" data-reset-neutral>恢复中性</button>' +
        '</div>' +
        '<div class="section-head"><span class="section-title">当前组合</span><span class="section-hint">按中性基准叠加</span></div>' +
        '<div class="list" style="max-height:96px" data-combolist>' + comboListHTML() + '</div>' +
        '<div class="range-head"><span>自动闭嘴</span><span class="rng">' + Math.round(S.ctrl.autoClose * 100) + '%</span></div>' +
        '<div class="axis" data-axis="autoClose"><div class="fill"></div></div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">表情管理</span><span class="section-hint">' + SETS[S.exprSet].label + '</span></div>' +
        '<div class="btn-row">' +
          '<button class="btn" data-open-modal="new-expression">新建</button>' +
          '<button class="btn" data-toast="重命名当前表情">重命名</button>' +
          '<button class="btn" data-toast="已复制当前表情">复制</button>' +
          '<button class="btn danger" data-toast="删除表情需二次确认">删除</button>' +
        '</div>' +
      '</div>';
  }

  function ctrlRowsHTML() {
    function signedRow(label, key) {
      var v = S.ctrl[key];
      var pct = Math.round((v - 0.5) * 200);
      return '<div class="range-head"><span>' + label + '</span><span class="rng" data-range="' + key + '">' + (pct > 0 ? "+" : "") + pct + '%</span></div>' +
        '<div class="axis" data-axis="ctrl" data-ctrl="' + key + '" data-signed="1"><div class="fill"></div></div>';
    }
    return '<div class="section">' +
        '<div class="section-head"><span class="section-title">Control Rig</span><span class="section-hint">FaceIt Control Rig 1.7</span></div>' +
        '<div class="note">66 根静态骨 + 4 组动态滑块（12 根）· 52 个驱动</div>' +
        '<div class="btn-row">' +
          '<button class="btn primary" data-toast="已生成可视化控制器">生成控制器</button>' +
          '<button class="btn" data-toast="已更新控制器">更新</button>' +
          '<button class="btn" data-reset-ctrl>归零</button>' +
        '</div>' +
        '<div class="section-head" style="padding:0"><span class="section-title">控制器分组</span><span class="section-hint">视口显示</span></div>' +
        '<div class="chip-row">' +
          '<button class="chip-tab on" data-ctrlg="all">全部</button>' +
          '<button class="chip-tab" data-ctrlg="brow">眉眼</button>' +
          '<button class="chip-tab" data-ctrlg="nose">鼻部</button>' +
          '<button class="chip-tab" data-ctrlg="mouth">嘴部</button>' +
          '<button class="chip-tab" data-ctrlg="jaw">下颌</button>' +
        '</div>' +
        '<div class="note">金色轴为当前选中控制器；Esc 取消拖动并恢复整份控制快照。</div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">当前控制器 · <span data-ctrl-title>下颌</span></span><span class="section-hint">c_jaw_target</span></div>' +
        '<div class="range-head"><span>张嘴 / 闭合</span><span class="rng" data-range="jawOpen">' + Math.round(S.ctrl.jawOpen * 100) + '%</span></div>' +
        '<div class="axis" data-axis="ctrl" data-ctrl="jawOpen"><div class="fill"></div></div>' +
        '<div class="range-head"><span>下颌左 / 右</span><span class="rng">jawLeft · jawRight</span></div>' +
        '<div class="axis pad" data-pad="jaw"><div class="knob" style="left:50%;top:50%"></div></div>' +
        '<div class="range-head"><span>左嘴角上扬</span><span class="rng" data-range="smileL">' + Math.round(S.ctrl.smileL * 100) + '%</span></div>' +
        '<div class="axis" data-axis="ctrl" data-ctrl="smileL"><div class="fill"></div></div>' +
        '<div class="range-head"><span>右嘴角上扬</span><span class="rng" data-range="smileR">' + Math.round(S.ctrl.smileR * 100) + '%</span></div>' +
        '<div class="axis" data-axis="ctrl" data-ctrl="smileR"><div class="fill"></div></div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">动态滑块</span><span class="section-hint">−100% ～ +100% · 中点归零</span></div>' +
        signedRow("mouthPucker · 嘟嘴", "pucker") +
        signedRow("mouthFunnel · 漏斗嘴", "funnel") +
        signedRow("tongueOut · 伸舌", "tongue") +
        signedRow("cheekPuff · 鼓腮", "cheek") +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">眼神</span><span class="section-hint">二维主控 + 三维跟踪</span></div>' +
        '<div class="range-head"><span>双眼主控 · 叠加单眼偏移</span><span class="rng">eyeLook</span></div>' +
        '<div class="axis pad" data-pad="gaze"><div class="knob" style="left:50%;top:50%"></div></div>' +
        '<div class="range-head"><span data-tracking-text>三维跟踪 ' + Math.round(S.ctrl.tracking * 100) + '% · 0% 使用二维主控</span><span class="rng">Damped Track</span></div>' +
        '<div class="axis" data-axis="ctrl" data-ctrl="tracking"><div class="fill"></div></div>' +
        '<div class="range-head"><span>目标位置 · 水平 / 垂直</span><span class="rng">c_eye_lookat</span></div>' +
        '<div class="axis pad" data-pad="target"><div class="knob" style="left:78%;top:30%"></div></div>' +
        '<div class="range-head"><span>目标距离 · 远 → 近</span><span class="rng" data-range="targetY">' + Math.round(S.ctrl.targetY * 100) + '%</span></div>' +
        '<div class="axis" data-axis="ctrl" data-ctrl="targetY"><div class="fill"></div></div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="range-head"><span>自动闭嘴</span><span class="rng" data-range="autoClose">' + Math.round(S.ctrl.autoClose * 100) + '%</span></div>' +
        '<div class="axis" data-axis="ctrl" data-ctrl="autoClose"><div class="fill"></div></div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">自定义控制器</span><span class="section-hint">模板</span></div>' +
        '<div class="btn-row">' +
          '<button class="btn" data-open-modal="new-controller">新建控制器</button>' +
          '<button class="btn" data-toast="已保存控制器模板">保存模板</button>' +
        '</div>' +
        '<div class="btn-row">' +
          '<button class="btn" data-toast="已读取控制器模板">读取模板</button>' +
          '<button class="btn" data-toast="已按控制轴重新排列">重新排列</button>' +
        '</div>' +
      '</div>';
  }

  function ctrlPaneHTML() { return ctrlRowsHTML(); }

  function shapeListHTML() {
    var set = SETS[S.shapeSet];
    var names = set.names.filter(function (n) {
      return !S.shapeFilter || n.toLowerCase().indexOf(S.shapeFilter.toLowerCase()) >= 0;
    });
    if (!names.length) return '<div class="list-empty">未找到匹配的形态键</div>';
    return names.map(function (n) {
      var v = S.shapeVals[n] || 0;
      return '<div class="list-row' + (S.shapeName === n ? " on" : "") + '" data-shape="' + n + '">' +
        '<span class="l-name">' + n + '</span>' +
        (CN[n] ? '<span class="l-cn">' + CN[n] + '</span>' : "") +
        '<span class="l-val' + (v > 0 ? " on" : "") + '">' + v.toFixed(2) + '</span></div>';
    }).join("");
  }

  function shapePaneHTML() {
    var cur = S.shapeName || "jawOpen";
    var v = S.shapeVals[cur] || 0;
    return '<div class="section">' +
        '<div class="section-head"><span class="section-title">形态键</span><span class="section-hint" data-shape-hint>' + SETS[S.shapeSet].label + ' · ' + SETS[S.shapeSet].names.length + ' 键</span></div>' +
        '<div class="note">四套经典动作共 130 个预设条目（52 ARKit · 46 Audio2Face · 21 音素 · 11 舌部），按动作集分别管理。</div>' +
        '<div class="btn-row">' +
          '<button class="btn primary" data-toast="已开始生成形态键">生成形态键</button>' +
          '<button class="btn" data-toast="形态键网格已保存">保存网格</button>' +
          '<button class="btn" data-toast="已读取形态键网格">读取网格</button>' +
        '</div>' +
        '<div class="search">' + ic("search") + '<input data-filter="shape" placeholder="搜索形态键" value="' + S.shapeFilter + '"></div>' +
        '<div class="list" data-shapelist>' + shapeListHTML() + '</div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="range-head"><span data-shape-current>' + cur + (CN[cur] ? " · " + CN[cur] : "") + '</span><span class="rng" data-shape-readout>' + v.toFixed(2) + '</span></div>' +
        '<div class="axis" data-axis="shape"><div class="fill"></div></div>' +
        '<div class="value-row"><span class="v-label">形态键权重</span>' +
          '<button class="mini-btn" data-shape-step="-0.05">−</button>' +
          '<span class="v-num" data-shape-readout2>' + v.toFixed(2) + '</span>' +
          '<button class="mini-btn" data-shape-step="0.05">+</button></div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">范围与编辑</span><span class="section-hint">0.00 ～ 1.00</span></div>' +
        '<div class="field" style="display:flex;gap:8px">' +
          '<div style="flex:1"><label class="note" style="display:block;margin-bottom:4px">最小值</label><input class="input" style="width:100%" value="0.00"></div>' +
          '<div style="flex:1"><label class="note" style="display:block;margin-bottom:4px">最大值</label><input class="input" style="width:100%" value="1.00"></div>' +
        '</div>' +
        '<div class="btn-row">' +
          '<button class="btn" data-toast="重命名形态键">重命名</button>' +
          '<button class="btn" data-toast="已镜像左右形态键">镜像</button>' +
          '<button class="btn" data-toast="已复制形态键">复制</button>' +
          '<button class="btn danger" data-toast="删除形态键需确认">删除</button>' +
        '</div>' +
      '</div>' +
      '<div class="section">' +
        '<div class="section-head"><span class="section-title">人工修形</span><span class="section-hint">独立修正层</span></div>' +
        '<div class="note">人工修形与自动烘焙数据分开保存；重新生成时保留手动修正。</div>' +
        '<button class="btn block primary" data-brush-start>进入人工修形</button>' +
        '<button class="btn block" data-toast="导出独立 GLB（不写入原始模型）">导出独立 GLB</button>' +
      '</div>';
  }

  /* ───────── 检查器 ───────── */
  function inspectorHTML() {
    function card(title, badge, body, extraHead) {
      return '<div class="card"><div class="card-head"><span class="heading">' + title + '</span>' +
        (badge ? '<span class="badge ' + badge[1] + '">' + badge[0] + '</span>' : "") +
        (extraHead || "") + '</div>' + body + '</div>';
    }
    var viewBtns = ["+X", "−Y 前", "−X", "+Y 后", "+Z 顶", "−Z 底"].map(function (l) {
      return '<button class="vbtn" data-toast="切换到视角 ' + l + '">' + l + '</button>';
    }).join("");

    var viewCard = card("视角", null, '<div class="view-btns">' + viewBtns + '</div>');

    var modelCard = card("模型操作", null,
      '<div class="insp-note">当前蒙皮 · SMPL-X 模板迁移</div>' +
      '<div class="note">面部</div>' +
      '<button class="btn block" data-toast="重新生成形态键：需要确认">重新生成形态键</button>' +
      '<button class="btn block disabled" title="功能暂未开放">重新绑定骨骼</button>');

    var objectPane = '<div class="search">' + ic("search") + '<input placeholder="搜索对象"></div>' +
      '<div class="tree">' +
        '<div class="tree-row"><span class="t-chev">' + ic("chevronDown") + '</span><span class="t-name">nren-12 角色 GLB</span><span class="t-cnt">4 对象</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
        '<div class="tree-row ind-1"><span class="t-chev">' + ic("chevronRight") + '</span><span class="t-name">HG_Body</span><span class="t-cnt">52 键</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
        '<div class="tree-row ind-1"><span class="t-chev">' + ic("chevronRight") + '</span><span class="t-name">HG_Eyes</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
        '<div class="tree-row ind-1"><span class="t-chev">' + ic("chevronRight") + '</span><span class="t-name">HG_TeethLower</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
        '<div class="tree-row ind-1"><span class="t-chev">' + ic("chevronRight") + '</span><span class="t-name">HG_TeethUpper</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>' +
      '</div>';

    var boneRows = [
      ["0", "chevronDown", "root", "", "控制", ""],
      ["1", "chevronDown", "pelvis", "", "", ""],
      ["2", "chevronDown", "spine_01", "", "", ""],
      ["3", "chevronDown", "chest", "", "", ""],
      ["4", "chevronDown", "neck", "", "", ""],
      ["5", "chevronDown", "head", "", "", ""],
      ["6", "chevronRight", "jaw", "", "控制", "amber"],
      ["6", "chevronRight", "eye_l", "", "控制", "blue"],
      ["6", "chevronRight", "eye_r", "", "控制", "pink"]
    ];
    var boneTree = boneRows.map(function (r) {
      var dot = r[5] ? '<span class="tree-dot" style="background:var(--data-' + r[5] + ')"></span>' : "";
      return '<div class="tree-row ind-' + r[0] + '"><span class="t-chev">' + ic(r[1]) + '</span><span class="t-name">' + r[2] + '</span>' +
        dot + (r[4] ? '<span class="t-tag">' + r[4] + '</span>' : "") + '</div>';
    }).join("");
    var bonePane = '<div class="note">按名称搜索骨骼；点击行可选择并查看权重热力图。</div>' +
      '<div class="search">' + ic("search") + '<input placeholder="搜索骨骼"><span class="note">28/58</span></div>' +
      '<div class="tree">' + boneTree + '</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-green)"></span>变形</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-gold)"></span>控制</div>';

    var regionNames = [["头", "1"], ["颈", "1"], ["躯干", "3"], ["上臂", "2"], ["前臂", "2"], ["手", "2"], ["大腿", "2"], ["小腿", "2"]];
    var regionPane = '<div class="note">区域沿用对象树行高与眼睛图标；点击名称短时高亮。</div>' +
      '<div class="tree">' + regionNames.map(function (r) {
        return '<div class="tree-row"><span class="t-chev">' + ic("chevronRight") + '</span><span class="t-name">' + r[0] + '</span><span class="t-cnt">' + r[1] + '</span><button class="eye-btn" data-eye>' + ic("eye") + '</button></div>';
      }).join("") + '</div>';

    var objTabsCard = '<div class="card"><div class="ins-tabs">' +
      '<button class="itab' + (S.insTab === "object" ? " on" : "") + '" data-itab="object">对象 <span class="tab-count">4</span></button>' +
      '<button class="itab' + (S.insTab === "bone" ? " on" : "") + '" data-itab="bone">骨骼 <span class="tab-count">58+5根</span></button>' +
      '<button class="itab' + (S.insTab === "region" ? " on" : "") + '" data-itab="region">区域 <span class="tab-count">15</span></button>' +
      '</div>' +
      '<div class="tab-pane" data-ipane="object"' + (S.insTab === "object" ? "" : " hidden") + '>' + objectPane + '</div>' +
      '<div class="tab-pane" data-ipane="bone"' + (S.insTab === "bone" ? "" : " hidden") + '>' + bonePane + '</div>' +
      '<div class="tab-pane" data-ipane="region"' + (S.insTab === "region" ? "" : " hidden") + '>' + regionPane + '</div>' +
      '</div>';

    var landmarkCard = card("关节点候选", ["草稿", "draft"],
      '<div class="insp-note">26 个低置信度 T-Pose 候选点</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-amber)"></span>琥珀 · 中心 / 面部</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-blue)"></span>蓝 · 角色左侧 (+X)</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-pink)"></span>粉 · 角色右侧 (−X)</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-silver)"></span>银环 · 位于几何体后方（X-Ray）</div>');

    var rigCard = card("骨架 · SHA 1.2", ["草稿", "draft"],
      '<div class="muted-line"><span>RIG · SHA Skeleton 1.2</span></div>' +
      '<div class="muted-line"><span>status: draft (confirm gate deferred)</span></div>' +
      '<div class="muted-line"><span>structure: 6/8 checks pass</span></div>' +
      '<div class="muted-line"><span>60 bones · 55 deform · 5 control</span></div>' +
      '<div class="muted-line"><span>vs Blender ref: 26/26 bones</span></div>');

    var skinCard = card("蒙皮 · P1-2", null,
      '<div class="kv-line"><span class="dot"></span><span>权重覆盖检查通过</span></div>' +
      '<div class="muted-line"><span class="mono">1e-5</span><span>最大偏差阈值</span></div>' +
      '<div class="kv-line"><span class="dot"></span><span>三模型交叉验证通过</span></div>');

    var poseCard = card("姿态 · 控制器", null,
      '<div class="kv-line"><span class="dot"></span><span>骨架 60 骨 · 探针 5 · 表情 5</span></div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-amber)"></span>中轴 / 面部锚点</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-blue)"></span>角色左侧 (+X)</div>' +
      '<div class="legend-row"><span class="sq" style="background:var(--data-pink)"></span>角色右侧 (−X)</div>' +
      '<div class="note">仅取主体网格 · 确认前需复核与修正</div>');

    return '<aside class="inspector"><div class="inspector-title">检查器</div>' +
      viewCard + modelCard + objTabsCard + landmarkCard + rigCard + skinCard + poseCard + '</aside>';
  }

  function statusbarHTML() {
    return '<div class="statusbar"><span data-render-status>GPU render → swapchain: 0.59 ms</span>' +
      '<span class="s-sep"></span>' +
      '<span>WGPU adapter: NVIDIA GeForce RTX 3050 Laptop GPU (Vulkan) (surface)</span>' +
      '<span class="s-right">模型已加载</span></div>';
  }

  /* ───────── 视口叠加：控制器线框（数据语义色） ───────── */
  function ctrlOverlayHTML() {
    return '<div class="ctrl-layer" data-ctrl-layer hidden>' +
      '<svg viewBox="0 0 1160 666" preserveAspectRatio="none">' +
        /* 嘴角 / 下颌 / 皱眉 / 眼神目标，位置对齐视口内模型面部（图源中央模型） */
        '<g class="ctrl-handle" data-handle="browL"><path class="wire" d="M566 172 Q580 162 596 169"/><circle class="knob-halo" cx="580" cy="166" r="9"/><circle class="knob" cx="580" cy="166" r="4"/></g>' +
        '<g class="ctrl-handle" data-handle="browR"><path class="wire" d="M616 169 Q632 162 646 172"/><circle class="knob-halo" cx="632" cy="166" r="9"/><circle class="knob" cx="632" cy="166" r="4"/></g>' +
        '<g class="ctrl-handle on" data-handle="jaw"><path class="wire" d="M574 250 Q606 262 638 250"/><path class="wire" d="M606 214 L606 248"/>' +
          '<circle class="knob-halo" cx="606" cy="248" r="12"/><circle class="knob" cx="606" cy="248" r="5"/>' +
          '<circle class="knob" cx="606" cy="248" r="12" fill="transparent" data-hit="jaw"/></g>' +
        '<g class="ctrl-handle" data-handle="smileL"><ellipse class="wire" cx="584" cy="215" rx="10" ry="5"/><circle class="knob" cx="574" cy="215" r="4"/><circle cx="574" cy="215" r="10" fill="transparent" data-hit="smileL"/></g>' +
        '<g class="ctrl-handle" data-handle="smileR"><ellipse class="wire" cx="628" cy="215" rx="10" ry="5"/><circle class="knob" cx="638" cy="215" r="4"/><circle cx="638" cy="215" r="10" fill="transparent" data-hit="smileR"/></g>' +
        '<g class="ctrl-handle" data-handle="gaze">' +
          '<line class="gaze-wire" x1="606" y1="196" x2="672" y2="166"/>' +
          '<circle class="gaze-target" cx="672" cy="166" r="5"/><circle class="knob-halo" cx="672" cy="166" r="11"/>' +
          '<circle cx="672" cy="166" r="13" fill="transparent" data-hit="gaze"/></g>' +
      '</svg>' +
      '<div class="ctrl-label" data-ctrl-label style="left:calc(52% + 6px);top:41%">jawOpen 35%</div>' +
      '</div>';
  }

  /* ───────── 时间轴 / 曲线 ───────── */
  function timelineHTML(mode) {
    if (!mode) return "";
    var collapsed = mode === "collapsed";
    var rows = [
      ["下颌", [0, 12, 28, 40, 52]],
      ["嘴部", [0, 6, 20, 34, 48]],
      ["眼睛", [0, 18, 35, 52]],
      ["头部", [0, 26, 52]]
    ];
    var body = rows.map(function (r) {
      var keys = r[1].map(function (f) {
        return '<span class="key' + (f === S.frame ? " on" : "") + '" style="left:' + (f / 52 * 100).toFixed(2) + '%" data-key-frame="' + f + '"></span>';
      }).join("");
      return '<div class="tl-row"><span class="tl-name">' + chev("chevronRight") + r[0] + '</span>' +
        '<div class="tl-track"><div class="tl-fill" style="width:' + (r[1][r[1].length - 1] / 52 * 100).toFixed(2) + '%"></div>' + keys + '</div></div>';
    }).join("");
    var ruler = [0, 10, 20, 30, 40, 50].map(function (f) {
      return '<span style="left:' + (f / 52 * 100).toFixed(2) + '%">' + f + '</span>';
    }).join("");
    var playhead = '<div class="tl-playhead" data-playhead style="left:calc(88px + (100% - 100px) * ' + (S.frame / 52).toFixed(3) + ')"></div>';

    var curve = '<svg viewBox="0 0 1000 150" preserveAspectRatio="none">' +
      '<g stroke="#2b303a" stroke-width="1">' +
        '<line x1="0" y1="38" x2="1000" y2="38"/><line x1="0" y1="75" x2="1000" y2="75"/><line x1="0" y1="112" x2="1000" y2="112"/>' +
        '<line x1="167" y1="0" x2="167" y2="150"/><line x1="333" y1="0" x2="333" y2="150"/><line x1="500" y1="0" x2="500" y2="150"/><line x1="667" y1="0" x2="667" y2="150"/><line x1="833" y1="0" x2="833" y2="150"/>' +
      '</g>' +
      '<path d="M0 118 C100 112 150 30 260 34 S420 118 520 112 C620 106 700 44 810 42 S940 92 1000 88" fill="none" stroke="var(--data-green)" stroke-width="2"/>' +
      '<path d="M0 96 C120 96 180 56 300 60 S470 100 580 96 C680 92 760 74 860 72 S960 84 1000 84" fill="none" stroke="var(--data-blue)" stroke-width="1.6" stroke-dasharray="5 4"/>' +
      '<g fill="var(--data-gold)">' +
        '<circle cx="0" cy="118" r="4"/><circle cx="260" cy="34" r="4.5"/><circle cx="520" cy="112" r="4"/><circle cx="810" cy="42" r="4"/><circle cx="1000" cy="88" r="4"/>' +
      '</g>' +
      '<g fill="#fff"><circle cx="520" cy="112" r="3"/></g>' +
      '<g stroke="var(--data-gold)" stroke-width="1.2" fill="none">' +
        '<line x1="470" y1="92" x2="520" y2="112"/><circle cx="470" cy="92" r="3" fill="var(--data-gold)"/>' +
        '<line x1="520" y1="112" x2="582" y2="108"/><circle cx="582" cy="108" r="3" fill="var(--data-gold)"/>' +
      '</g>' +
      '<line x1="112" y1="0" x2="112" y2="150" stroke="var(--accent)" stroke-width="1"/>' +
      '</svg>';

    return '<div class="timeline' + (collapsed ? " collapsed" : "") + '" data-timeline>' +
      '<div class="tl-bar">' +
        '<span class="tl-title">动画</span>' +
        '<button class="tl-select" data-toast="切换动作片段（原型示例）">组合 · 未命名 ' + chev("chevronDown") + '</button>' +
        '<span class="vsep" style="height:16px"></span>' +
        '<button class="tl-btn" data-tl="start" title="上一关键帧">' + ic("prev") + '</button>' +
        '<button class="tl-btn" data-tl="stepBack" title="上一帧">' + ic("stepBack") + '</button>' +
        '<button class="tl-btn play" data-tl="play" title="播放 / 暂停">' + ic("play") + '</button>' +
        '<button class="tl-btn" data-tl="stepAhead" title="下一帧">' + ic("stepAhead") + '</button>' +
        '<button class="tl-btn" data-tl="end" title="下一关键帧">' + ic("next") + '</button>' +
        '<span class="tl-frame">第 <span data-frame>' + S.frame + '</span> 帧 / 53</span>' +
        '<span class="spacer"></span>' +
        '<button class="chip-tab' + (mode !== "curve" ? " on" : "") + '" data-bottom="timeline">时间轴</button>' +
        '<button class="chip-tab' + (mode === "curve" ? " on" : "") + '" data-bottom="curve">曲线</button>' +
        '<button class="tl-expand" data-tl="toggle">' + (collapsed ? "展开 ▴" : "收起 ▾") + '</button>' +
      '</div>' +
      '<div class="tl-body" data-tlbody' + (collapsed || mode === "curve" ? " hidden" : "") + '>' +
        '<div class="tl-ruler">' + ruler + '</div>' + body + playhead +
      '</div>' +
      '<div class="tl-body" data-curvebody' + (mode === "curve" ? "" : " hidden") + '>' +
        '<div class="curve-legend"><span class="cl"><i style="background:var(--data-green)"></i>jawOpen</span>' +
        '<span class="cl"><i style="background:var(--data-blue)"></i>mouthSmileLeft</span>' +
        '<span class="cl"><i style="background:var(--data-gold)"></i>关键帧 / 切线手柄</span>' +
        '<span class="cl" style="margin-left:auto">插值：贝塞尔</span></div>' +
        '<div class="curve-wrap">' + curve + '</div>' +
      '</div>' +
      '</div>';
  }

  /* 修形工具条 + 笔刷光标 */
  function brushHTML() {
    return '<div class="brush-tools" data-brush-tools hidden>' +
      '<span class="bt-title">人工修形 · jawOpen</span>' +
      '<span class="sep"></span>' +
      '<span class="bt-field">半径 <span class="axis" data-axis="brush" data-value="0.42" style="width:56px"><div class="fill"></div></span> <span class="bt-val">42%</span></span>' +
      '<span class="bt-field">强度 <span class="axis" data-axis="brush" data-value="0.6" style="width:56px"><div class="fill"></div></span> <span class="bt-val">60%</span></span>' +
      '<button class="btn xs on-toggle" data-toggle-btn>左右对称</button>' +
      '<span class="sep"></span>' +
      '<button class="btn xs" data-toast="已撤销一笔修形">撤销</button>' +
      '<button class="btn xs" data-toast="已重做一笔修形">重做</button>' +
      '<span class="sep"></span>' +
      '<button class="btn xs primary" data-toast="人工修形已保存到独立修正层">保存修正</button>' +
      '<button class="btn xs" data-brush-exit>退出修形</button>' +
      '</div><div class="brush-cursor" data-brush-cursor></div>';
  }

  /* ───────── 弹窗 ───────── */
  function modalShell(id, title, body, foot, wide) {
    return '<div class="modal-backdrop" data-modal="' + id + '" hidden>' +
      '<div class="modal' + (wide ? " wide" : "") + '"><div class="modal-title">' + title + '</div>' +
      '<div class="modal-body">' + body + '</div><div class="modal-foot">' + foot + '</div></div></div>';
  }
  function modalsHTML() {
    function foot(cancelText, okText, okAttr) {
      return '<button class="btn" data-close-modal>' + cancelText + '</button><button class="btn primary" ' + (okAttr || 'data-close-modal data-toast="已创建"') + '>' + okText + '</button>';
    }
    var m1 = modalShell("new-expression", "新建表情",
      '<div class="field"><label>表情名称</label><input class="input" data-draft value="mouthSmileNew"></div>' +
      '<div class="field"><label>初始内容</label><select class="select"><option>复制当前组合（3 个表情叠加）</option><option>中性（空白）</option><option>复制当前选中表情</option></select></div>' +
      '<label class="check"><input type="checkbox" checked>自动生成左右配对（mouthSmileNewLeft / Right）</label>' +
      '<div class="note">新建后保存在当前动作集，不修改已有预设。</div>',
      foot("取消", "创建", 'data-close-modal data-toast="已创建表情 mouthSmileNew"'));
    var m2 = modalShell("new-controller", "新建自定义控制器",
      '<div class="field"><label>控制器名称</label><input class="input" data-draft value="c_custom_slider"></div>' +
      '<div class="field"><label>关联形态键</label><select class="select"><option>jawOpen</option><option>mouthSmileLeft</option><option>mouthPucker</option></select></div>' +
      '<div class="field-row"><div class="field"><label>最小控制量</label><input class="input" value="-1.00"></div>' +
      '<div class="field"><label>最大控制量</label><input class="input" value="1.00"></div></div>' +
      '<div class="field"><label>视口排列</label><select class="select"><option>自动排列（追加到参考滑块）</option><option>放置在当前选中轴</option></select></div>' +
      '<label class="check"><input type="checkbox" checked>显示为双向滑块（−100% ～ +100%）</label>',
      foot("取消", "创建控制器", 'data-close-modal data-toast="已创建自定义控制器 c_custom_slider"'));
    var m3 = modalShell("bind-settings", "绑定设置",
      '<div class="field"><label>权重算法</label><select class="select"><option>FaceIt Smart Bind（Bone Heat + 凸包）</option><option>Bone Heat 自动权重</option><option>修改器权重转移</option></select></div>' +
      '<div class="field-row"><div class="field"><label>平滑轮次</label><input class="input" value="10"></div>' +
      '<div class="field"><label>精度阈值</label><input class="input" value="1e-5"></div></div>' +
      '<label class="check"><input type="checkbox" checked>归一化每顶点权重</label>' +
      '<label class="check"><input type="checkbox" checked>保留已有人工权重</label>' +
      '<div class="note-box info">绑定只写入当前工程缓存，不覆盖原始 GLB。</div>',
      foot("取消", "开始绑定", 'data-close-modal data-toast="已开始按设置重新绑定"'), true);
    var m4 = modalShell("regenerate-confirm", "重新生成确认",
      '<div class="note-box">重新生成会重算 52 个面部形态键并备份现有数据。原始模型与身体 60 骨不受影响。</div>' +
      '<label class="check"><input type="checkbox" checked>保留人工修形（独立修正层）</label>' +
      '<label class="check"><input type="checkbox" checked>保留手动校准参数</label>' +
      '<div class="field"><label>旧数据备份</label><input class="input" value="workspace/backup/face-shapes-Arkit.bak" disabled></div>',
      foot("取消", "备份并重新生成", 'data-close-modal data-toast="已备份旧数据并开始重新生成"'));
    var m5 = modalShell("bake-settings", "烘焙设置",
      '<div class="field-row"><div class="field"><label>起始帧</label><input class="input" value="1"></div>' +
      '<div class="field"><label>结束帧</label><input class="input" value="53"></div></div>' +
      '<div class="field"><label>烘焙方向</label><select class="select"><option>控制器 → 形态键（整段正向烘焙）</option><option>形态键 → 控制器（整段反烘焙）</option></select></div>' +
      '<div class="field"><label>输出策略</label><select class="select"><option>另存副本（不覆盖现有轨道）</option><option>覆盖当前轨道（备份为 .bak）</option></select></div>' +
      '<div class="note-box">反烘焙到无法唯一表示的通道会明确报错，不会静默截断或覆盖。</div>',
      foot("取消", "开始烘焙", 'data-close-modal data-toast="已开始整段烘焙"'), true);
    var m6 = modalShell("export-glb", "导出独立 GLB",
      '<div class="field"><label>导出路径</label><input class="input" value="D:/exports/role-1_face.glb"></div>' +
      '<label class="check"><input type="checkbox" checked>包含面部形态键（52 个 ARKit 键）</label>' +
      '<label class="check"><input type="checkbox" checked>包含当前动画轨道</label>' +
      '<label class="check"><input type="checkbox" checked disabled>保持原始 GLB 只读不覆盖</label>' +
      '<div class="note-box info">导出文件独立保存，可重新导入其它工程；材质与贴图沿用原模型。</div>',
      foot("取消", "导出", 'data-close-modal data-toast="已导出独立 GLB（未覆盖原模型）"'), true);
    var m7 = modalShell("task-progress", "正在生成面部形态键",
      '<div class="task-line"><span>阶段 2/3 · 写入顶点位移</span><span class="pct" data-task-pct>62%</span></div>' +
      '<div class="progress"><div class="progress-bar" data-task-bar style="width:62%"></div></div>' +
      '<div class="note">可随时取消；已完成的阶段会保留，不会写入半成品轨道。</div>' +
      '<div class="note-box info" data-task-note>预计剩余 4 秒 · 实际耗时取决于模型顶点数。</div>',
      '<button class="btn" data-close-modal>关闭</button><button class="btn danger" data-task-cancel>取消任务</button>');
    var m8 = modalShell("task-error", "生成中断",
      '<div class="note-box" style="background:rgba(224,106,106,.1);border-color:rgba(224,106,106,.35);color:#f2b3b3">写入 <span class="mono">face-shapes-Arkit.bin</span> 失败：磁盘空间不足。已保留原有形态键与 .bak 备份，未修改工程。</div>' +
      '<div class="field"><label>日志摘要</label><input class="input" value="ENOSPC · 阶段 3/3 · 第 41 键" disabled></div>',
      '<button class="btn" data-close-modal>关闭</button><button class="btn" data-close-modal data-toast="已打开备份目录">查看备份</button><button class="btn primary" data-close-modal data-toast="已重试任务">重试</button>');
    return m1 + m2 + m3 + m4 + m5 + m6 + m7 + m8;
  }

  /* ───────── 组装 ───────── */
  function studioHTML(cfg) {
    return menubarHTML() + topbarHTML() +
      '<div class="app">' +
        '<div class="workspace">' +
          '<div class="viewport">' +
            '<img class="model-bg" src="faceit-model-view.png" alt="角色模型视口示意" draggable="false">' +
            gizmoHTML() + railHTML() +
            annotationDrawerHTML() + correctionDrawerHTML() + previewDrawerHTML() +
            ctrlOverlayHTML() + brushHTML() +
            timelineHTML(cfg.bottom || null) +
            '<div class="toast" data-toast></div>' +
          '</div>' +
          inspectorHTML() +
        '</div>' +
        statusbarHTML() +
      '</div>' + modalsHTML();
  }

  function mount(cfg) {
    cfg = cfg || {};
    S.root = document.getElementById(cfg.root || "app-root");
    if (!S.root) return;
    S.drawer = cfg.drawer || null;
    S.tab = cfg.tab || "rig";
    S.insTab = cfg.insTab || "object";
    S.bottom = cfg.bottom || null;
    S.brush = false;
    S.root.innerHTML = '<div class="studio">' + studioHTML(cfg) + '</div>';
    /* cfg.bottom 可能是 timeline / curve / collapsed / null */
    hydrate(S.root);
    S.bottom = cfg.bottom || null;
    applyBottomState();
    applyDrawer();
    applyTab();
    if (cfg.exprSet) { /* reserved */ }
    updateExprUI();
    updateShapeUI();
    updateCtrlUI();
    if (cfg.modal) openModal(cfg.modal);
    if (cfg.brush) enterBrush();
    bindPointer();
  }

  /* ───────── 面板切换 ───────── */
  function applyDrawer() {
    if (!S.root) return;
    qa(".drawer").forEach(function (d) { d.hidden = d.getAttribute("data-drawer") !== S.drawer; });
    var rail = q("[data-rail-bar]");
    if (rail) rail.hidden = !!S.drawer;
    qa("[data-rail]").forEach(function (b) { b.classList.toggle("on", b.getAttribute("data-rail") === S.drawer); });
    updateOverlay();
  }
  function applyTab() {
    qa("[data-ptab]").forEach(function (b) { b.classList.toggle("on", b.getAttribute("data-ptab") === S.tab); });
    qa(".preview-pane").forEach(function (p) { p.hidden = p.getAttribute("data-pane") !== S.tab; });
    updateOverlay();
  }
  function updateOverlay() {
    var show = S.drawer === "preview" && S.tab === "ctrl" && !S.brush;
    var layer = q("[data-ctrl-layer]");
    if (layer) layer.hidden = !show;
  }

  /* ───────── 表情 ───────── */
  function updateExprUI() {
    if (!q("[data-exprlist]")) return;
    q("[data-exprlist]").innerHTML = exprListHTML();
    hydrate(q("[data-exprlist]"));
    var combo = q("[data-combolist]");
    if (combo) { combo.innerHTML = comboListHTML(); hydrate(combo); }
    var readout = q("[data-expr-readout]");
    if (readout) readout.textContent = Math.round(S.exprVal * 100) + "%";
    var r2 = q("[data-expr-readout2]");
    if (r2) r2.textContent = Math.round(S.exprVal * 100) + "%";
    var cur = q("[data-expr-current]");
    if (cur) cur.textContent = S.exprName ? "当前表情 · " + S.exprName : "当前表情 · 未选择";
    var axis = q('.axis[data-axis="expr"]');
    if (axis) setAxisVisual(axis, S.exprVal);
    var hint = q("[data-expr-hint]");
    if (hint) hint.textContent = SETS[S.exprSet].label + " · " + SETS[S.exprSet].names.length + " 项";
    qa("[data-exprset]").forEach(function (b) { b.classList.toggle("on", b.getAttribute("data-exprset") === S.exprSet); });
    qa("[data-exprcat]").forEach(function (b) { b.classList.toggle("on", b.getAttribute("data-exprcat") === S.exprCat); });
  }
  function selectExpr(name) {
    if (S.exprName === name) { S.exprName = ""; }
    else {
      S.exprName = name;
      var item = S.combo.find(function (c) { return c.name === name; });
      S.exprVal = item ? item.value : 0.65;
    }
    updateExprUI();
    if (S.exprName) toast("预览表情：" + S.exprName + " · " + Math.round(S.exprVal * 100) + "%");
  }
  function mirrorCombo() {
    S.mirrored = !S.mirrored;
    S.combo.forEach(function (c) {
      if (/Left$/.test(c.name)) c.name = c.name.replace(/Left$/, "Right");
      else if (/Right$/.test(c.name)) c.name = c.name.replace(/Right$/, "Left");
    });
    if (S.exprName) {
      if (/Left$/.test(S.exprName)) S.exprName = S.exprName.replace(/Left$/, "Right");
      else if (/Right$/.test(S.exprName)) S.exprName = S.exprName.replace(/Right$/, "Left");
    }
    updateExprUI();
    toast(S.mirrored ? "已镜像当前组合（再次点击恢复）" : "已恢复原组合方向");
  }
  function resetNeutral() {
    S.exprName = "";
    S.exprVal = 0.65;
    S.combo.forEach(function (c) { c.value = 0; });
    S.shapeVals = {};
    S.ctrl.jawOpen = 0; S.ctrl.smileL = 0; S.ctrl.smileR = 0;
    updateExprUI(); updateShapeUI(); updateCtrlUI();
    toast("已恢复中性：当前组合已归零，未写入关键帧");
  }

  /* ───────── 形态键 ───────── */
  function updateShapeUI() {
    if (!q("[data-shapelist]")) return;
    q("[data-shapelist]").innerHTML = shapeListHTML();
    hydrate(q("[data-shapelist]"));
    var cur = S.shapeName || "jawOpen";
    var v = S.shapeVals[cur] || 0;
    var c = q("[data-shape-current]");
    if (c) c.textContent = cur + (CN[cur] ? " · " + CN[cur] : "");
    var r = q("[data-shape-readout]");
    if (r) r.textContent = v.toFixed(2);
    var r2 = q("[data-shape-readout2]");
    if (r2) r2.textContent = v.toFixed(2);
    var axis = q('.axis[data-axis="shape"]');
    if (axis) setAxisVisual(axis, v);
    var hint = q("[data-shape-hint]");
    if (hint) hint.textContent = SETS[S.shapeSet].label + " · " + SETS[S.shapeSet].names.length + " 键";
  }
  function selectShape(name) {
    S.shapeName = name;
    updateShapeUI();
  }
  function stepShape(delta) {
    var cur = S.shapeName || "jawOpen";
    S.shapeVals[cur] = Math.max(0, Math.min(1, (S.shapeVals[cur] || 0) + delta));
    updateShapeUI();
  }

  /* ───────── 控制器 ───────── */
  function setAxisVisual(axis, v, signed) {
    v = Math.max(0, Math.min(1, v));
    var fill = axis.querySelector(".fill");
    var knob = axis.querySelector(".knob");
    if (!fill) return;
    if (signed) {
      var left = Math.min(v, 0.5) * 100;
      fill.style.left = left + "%";
      fill.style.width = (Math.abs(v - 0.5) * 100) + "%";
    } else {
      fill.style.left = "0%";
      fill.style.width = (v * 100) + "%";
    }
    if (knob && !axis.classList.contains("pad")) knob.style.left = (v * 100) + "%";
  }
  function setPadVisual(pad, x, y) {
    var knob = pad.querySelector(".knob");
    if (!knob) return;
    knob.style.left = (x * 100) + "%";
    knob.style.top = (y * 100) + "%";
  }
  function ctrlLabelText() {
    var c = S.ctrl;
    if (S.selectedCtrl === "jaw") return "jawOpen " + Math.round(c.jawOpen * 100) + "%";
    if (S.selectedCtrl === "smileL") return "mouthSmileLeft " + Math.round(c.smileL * 100) + "%";
    if (S.selectedCtrl === "smileR") return "mouthSmileRight " + Math.round(c.smileR * 100) + "%";
    if (S.selectedCtrl === "gaze") return "look_at " + (c.targetX * 2 - 1).toFixed(2) + ", " + (c.targetY * 2 - 1).toFixed(2);
    return "c_jaw_target";
  }
  function updateCtrlUI() {
    if (!q("[data-ctrl]")) return;
    qa('.axis[data-axis="ctrl"]').forEach(function (a) {
      var key = a.getAttribute("data-ctrl");
      if (!(key in S.ctrl)) return;
      setAxisVisual(a, S.ctrl[key], a.getAttribute("data-signed") === "1");
      var out = q('[data-range="' + key + '"]');
      if (out) {
        if (a.getAttribute("data-signed") === "1") {
          var pct = Math.round((S.ctrl[key] - 0.5) * 200);
          out.textContent = (pct > 0 ? "+" : "") + pct + "%";
        } else out.textContent = Math.round(S.ctrl[key] * 100) + "%";
      }
    });
    var autoAxis = q('.axis[data-axis="autoClose"]');
    if (autoAxis) setAxisVisual(autoAxis, S.ctrl.autoClose);
    var tr = q("[data-tracking-text]");
    if (tr) tr.textContent = "三维跟踪 " + Math.round(S.ctrl.tracking * 100) + "% · 0% 使用二维主控";
    qa('.axis.pad[data-pad]').forEach(function (p) {
      var kind = p.getAttribute("data-pad");
      if (kind === "target") setPadVisual(p, S.ctrl.targetX, S.ctrl.targetY);
      if (kind === "gaze") setPadVisual(p, 0.5, 0.5);
      if (kind === "jaw") setPadVisual(p, 0.5, 0.5);
    });
    /* 视口手柄 */
    var jawLabel = q("[data-ctrl-label]");
    if (jawLabel) jawLabel.textContent = ctrlLabelText();
    var jawG = q('[data-handle="jaw"]');
    if (jawG) {
      var yOff = 248 + S.ctrl.jawOpen * 26;
      jawG.querySelectorAll(".knob").forEach(function (k) { k.setAttribute("cy", yOff); });
      jawG.querySelector(".wire:nth-of-type(2)") && jawG.querySelectorAll(".wire")[1].setAttribute("d", "M606 214 L606 " + (yOff - 6));
    }
    var sl = q('[data-handle="smileL"]');
    if (sl) { var lx = 574 - S.ctrl.smileL * 14; sl.querySelectorAll(".knob").forEach(function (k) { k.setAttribute("cx", lx); }); }
    var sr = q('[data-handle="smileR"]');
    if (sr) { var rx = 638 + S.ctrl.smileR * 14; sr.querySelectorAll(".knob").forEach(function (k) { k.setAttribute("cx", rx); }); }
    var gz = q('[data-handle="gaze"]');
    if (gz) {
      var gx = 606 + S.ctrl.targetX * 74, gy = 206 - S.ctrl.targetY * 46;
      gz.querySelectorAll("line").forEach(function (l) { l.setAttribute("x2", gx); l.setAttribute("y2", gy); });
      gz.querySelectorAll("circle").forEach(function (c) { if (c.getAttribute("r") !== "13") { c.setAttribute("cx", gx); c.setAttribute("cy", gy); } });
    }
    /* 选中态 */
    qa("[data-handle]").forEach(function (g) { g.classList.toggle("on", g.getAttribute("data-handle") === S.selectedCtrl); });
    var title = q("[data-ctrl-title]");
    if (title) title.textContent = ({ jaw: "下颌", smileL: "左嘴角", smileR: "右嘴角", gaze: "眼神目标" }[S.selectedCtrl] || "下颌");
  }
  function resetCtrl() {
    S.ctrl.jawOpen = 0; S.ctrl.smileL = 0; S.ctrl.smileR = 0; S.ctrl.tracking = 0;
    S.ctrl.targetX = 0.5; S.ctrl.targetY = 0.5; S.ctrl.autoClose = 0;
    ["pucker", "funnel", "tongue", "cheek"].forEach(function (k) { S.ctrl[k] = 0.5; });
    updateCtrlUI();
    toast("控制量已全部归零");
  }

  /* ───────── 底部时间轴 ───────── */
  function applyBottomState() {
    var tl = q("[data-timeline]");
    if (!tl) return;
    var mode = S.bottom;
    tl.classList.toggle("collapsed", mode === "collapsed" || !mode);
    var body = q("[data-tlbody]"), curve = q("[data-curvebody]");
    if (body) body.hidden = !mode || mode === "collapsed" || mode === "curve";
    if (curve) curve.hidden = mode !== "curve";
    qa("[data-bottom]").forEach(function (b) {
      b.classList.toggle("on", b.getAttribute("data-bottom") === (mode === "curve" ? "curve" : "timeline"));
    });
    var exp = q('[data-tl="toggle"]');
    if (exp) exp.textContent = (mode === "collapsed" || !mode) ? "展开 ▴" : "收起 ▾";
  }
  function setBottom(mode) {
    S.bottom = mode;
    if (!q("[data-timeline]")) return;
    if (mode === "timeline" || mode === "curve") {
      var tl = q("[data-timeline]");
      tl.classList.remove("collapsed");
    }
    applyBottomState();
    if (mode === "collapsed") stopPlaying();
  }
  function updateFrame(f) {
    S.frame = ((f % 53) + 53) % 53;
    qa("[data-frame]").forEach(function (el) { el.textContent = S.frame; });
    var head = q("[data-playhead]");
    if (head) head.style.left = "calc(88px + (100% - 100px) * " + (S.frame / 52).toFixed(4) + ")";
    qa(".tl-track .key").forEach(function (k) {
      k.classList.toggle("on", Number(k.getAttribute("data-key-frame")) === S.frame);
    });
  }
  function stopPlaying() {
    if (S.playing) { clearInterval(S.playing); S.playing = null; }
    var btn = q('[data-tl="play"]');
    if (btn) { btn.setAttribute("data-icon", "play"); btn.setAttribute("data-icon-done", "0"); hydrate(btn); }
  }
  function togglePlay() {
    if (S.playing) { stopPlaying(); toast("已暂停播放"); return; }
    if (S.bottom === "collapsed" || !S.bottom) setBottom("timeline");
    var btn = q('[data-tl="play"]');
    if (btn) { btn.setAttribute("data-icon", "pause"); btn.setAttribute("data-icon-done", "0"); hydrate(btn); }
    toast("播放已保存动作 · 30 fps");
    S.playing = setInterval(function () {
      if (S.frame >= 52) { stopPlaying(); return; }
      updateFrame(S.frame + 1);
    }, 120);
  }

  /* ───────── 人工修形 ───────── */
  function enterBrush() {
    S.brush = true;
    q("[data-brush-tools]").hidden = false;
    q(".studio").classList.add("corrective-mode");
    updateOverlay();
    toast("人工修形：在模型上拖动涂抹，Esc 退出");
  }
  function exitBrush() {
    S.brush = false;
    if (q("[data-brush-tools]")) q("[data-brush-tools]").hidden = true;
    if (q(".studio")) q(".studio").classList.remove("corrective-mode");
    updateOverlay();
  }

  /* ───────── 弹窗 ───────── */
  function openModal(name) {
    qa(".modal-backdrop").forEach(function (m) { m.hidden = m.getAttribute("data-modal") !== name; });
    if (name === "task-progress") startTask();
    if (name === "task-error") stopTask();
  }
  function closeModals() {
    qa(".modal-backdrop").forEach(function (m) { m.hidden = true; });
    stopTask();
  }
  var taskTimer = null;
  function startTask() {
    stopTask();
    var pct = 62, bar = q("[data-task-bar]"), p = q("[data-task-pct]");
    taskTimer = setInterval(function () {
      pct = Math.min(100, pct + 2);
      if (bar) bar.style.width = pct + "%";
      if (p) p.textContent = pct + "%";
      if (pct >= 100) {
        stopTask();
        var note = q("[data-task-note]");
        if (note) note.textContent = "任务完成：已写入 52 个形态键，原轨道未被覆盖。";
      }
    }, 700);
  }
  function stopTask() { if (taskTimer) { clearInterval(taskTimer); taskTimer = null; } }

  /* ───────── 指针拖动 ───────── */
  var drag = null;
  function relPos(el, e) {
    var r = el.getBoundingClientRect();
    return [(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height];
  }
  function bindPointer() {
    /* 面板 axis / pad */
    qa(".axis").forEach(function (axis) {
      axis.addEventListener("pointerdown", function (e) {
        if (S.brush && !axis.closest(".brush-tools")) return;
        e.preventDefault();
        var start = relPos(axis, e);
        var kind = axis.getAttribute("data-axis") || (axis.classList.contains("pad") ? "pad" : "");
        if (kind === "expr") {
          axis.setPointerCapture(e.pointerId);
          var move = function (ev) {
            var p = relPos(axis, ev);
            S.exprVal = Math.max(0, Math.min(1, p[0]));
            if (S.exprName) {
              var item = S.combo.find(function (c) { return c.name === S.exprName; });
              if (!item) { item = { name: S.exprName, value: 0, on: true }; S.combo.push(item); }
              item.value = S.exprVal;
            }
            updateExprUI();
          };
          axis.onpointermove = move; axis.onpointerup = function () { axis.onpointermove = null; };
          move(e);
        } else if (kind === "ctrl" || kind === "autoClose" || kind === "shape") {
          axis.setPointerCapture(e.pointerId);
          var mv = function (ev) {
            var p = relPos(axis, ev);
            if (kind === "ctrl") {
              var key = axis.getAttribute("data-ctrl");
              S.ctrl[key] = Math.max(0, Math.min(1, p[0]));
              updateCtrlUI();
            } else if (kind === "autoClose") {
              S.ctrl.autoClose = Math.max(0, Math.min(1, p[0]));
              updateCtrlUI();
            } else if (kind === "shape") {
              var cur = S.shapeName || "jawOpen";
              S.shapeVals[cur] = Math.max(0, Math.min(1, p[0]));
              updateShapeUI();
            }
          };
          axis.onpointermove = mv; axis.onpointerup = function () { axis.onpointermove = null; };
          mv(e);
        } else if (axis.classList.contains("pad")) {
          axis.setPointerCapture(e.pointerId);
          var padKind = axis.getAttribute("data-pad");
          var mp = function (ev) {
            var p = relPos(axis, ev);
            var x = Math.max(0, Math.min(1, p[0])), y = Math.max(0, Math.min(1, p[1]));
            if (padKind === "target") { S.ctrl.targetX = x; S.ctrl.targetY = 1 - y; }
            if (padKind === "jaw") { S.ctrl.jawOpen = 1 - y; S.ctrl.smileL = x; }
            setPadVisual(axis, x, y);
            updateCtrlUI();
          };
          axis.onpointermove = mp; axis.onpointerup = function () { axis.onpointermove = null; };
          mp(e);
        }
      });
    });

    /* 视口控制器手柄 */
    var layer = q("[data-ctrl-layer]");
    if (layer) {
      var svg = layer.querySelector("svg");
      var vp = q(".viewport");
      qa(".ctrl-handle").forEach(function (g) {
        g.addEventListener("pointerenter", function () { g.classList.add("hover"); });
        g.addEventListener("pointerleave", function () { g.classList.remove("hover"); });
        g.addEventListener("pointerdown", function (e) {
          e.preventDefault();
          e.stopPropagation();
          var handle = g.getAttribute("data-handle");
          S.selectedCtrl = handle;
          updateCtrlUI();
          drag = { handle: handle, x: e.clientX, y: e.clientY, ctrl: Object.assign({}, S.ctrl) };
          if (svg) svg.setPointerCapture(e.pointerId);
        });
      });
      document.addEventListener("pointermove", function (e) {
        if (!drag) return;
        var vpRect = svg.getBoundingClientRect();
        var dx = (e.clientX - drag.x) / vpRect.width * 1160;
        var dy = (e.clientY - drag.y) / vpRect.height * 666;
        if (drag.handle === "jaw") S.ctrl.jawOpen = Math.max(0, Math.min(1, drag.ctrl.jawOpen + dy / 80));
        if (drag.handle === "smileL") S.ctrl.smileL = Math.max(0, Math.min(1, drag.ctrl.smileL - dx / 40));
        if (drag.handle === "smileR") S.ctrl.smileR = Math.max(0, Math.min(1, drag.ctrl.smileR + dx / 40));
        if (drag.handle === "gaze") {
          S.ctrl.targetX = Math.max(0, Math.min(1, drag.ctrl.targetX + dx / 74));
          S.ctrl.targetY = Math.max(0, Math.min(1, drag.ctrl.targetY - dy / 46));
        }
        updateCtrlUI();
      });
      document.addEventListener("pointerup", function () { drag = null; });
      document.addEventListener("keydown", function (e) {
        if (e.key === "Escape") {
          if (drag) { S.ctrl = Object.assign({}, drag.ctrl); drag = null; updateCtrlUI(); toast("已取消拖动，恢复整份控制快照"); }
          else if (S.brush) exitBrush();
          else if (qa(".modal-backdrop:not([hidden])").length) closeModals();
        }
      });
    }

    /* 修形笔刷光标 */
    var vpEl = q(".viewport");
    var cursor = q("[data-brush-cursor]");
    if (vpEl && cursor) {
      vpEl.addEventListener("pointermove", function (e) {
        if (!S.brush) return;
        var r = vpEl.getBoundingClientRect();
        cursor.style.left = (e.clientX - r.left - 27) + "px";
        cursor.style.top = (e.clientY - r.top - 27) + "px";
      });
      vpEl.addEventListener("pointerdown", function () {
        if (S.brush && !drag) toast("已写入一笔人工修形（独立修正层）");
      });
    }
  }

  /* ───────── 全局事件（原型页面内 + 视口内） ───────── */
  document.addEventListener("click", function (e) {
    if (!S.root) return;
    var proto = e.target.closest("[data-proto]");
    if (proto) {
      var parts = proto.getAttribute("data-proto").split(":");
      if (parts[0] === "drawer") { S.drawer = parts[1] || null; applyDrawer(); }
      if (parts[0] === "tab") { S.tab = parts[1]; applyTab(); }
      if (parts[0] === "bottom") setBottom(parts[1]);
      if (parts[0] === "modal") openModal(parts[1]);
      if (parts[0] === "neutral") resetNeutral();
      if (parts[0] === "ctrl-neutral") resetCtrl();
      return;
    }
    if (!S.root.contains(e.target)) return;

    var t;
    if ((t = e.target.closest("[data-rail]"))) {
      var name = t.getAttribute("data-rail");
      S.drawer = name;
      applyDrawer();
      toast(name === "annotation" ? "标注面板 · 保留当前预览编辑状态"
        : name === "preview" ? "面部预览面板 · 保留当前标注草稿"
        : "校正面板");
      return;
    }
    if ((t = e.target.closest("[data-close-drawer]"))) {
      S.drawer = null; applyDrawer(); return;
    }
    if ((t = e.target.closest("[data-ptab]"))) {
      S.tab = t.getAttribute("data-ptab"); applyTab(); return;
    }
    if ((t = e.target.closest("[data-exprset]"))) {
      S.exprSet = t.getAttribute("data-exprset"); S.exprCat = "all"; S.exprFilter = "";
      var inp = q('[data-filter="expr"]'); if (inp) inp.value = "";
      updateExprUI();
      toast("已切换动作集：" + SETS[S.exprSet].label + "（需重新计算网格）");
      return;
    }
    if ((t = e.target.closest("[data-exprcat]"))) {
      S.exprCat = t.getAttribute("data-exprcat"); updateExprUI(); return;
    }
    if ((t = e.target.closest("[data-expr]"))) {
      selectExpr(t.getAttribute("data-expr")); return;
    }
    if ((t = e.target.closest("[data-combo]"))) {
      var cn = t.getAttribute("data-combo");
      var item = S.combo.find(function (c) { return c.name === cn; });
      if (item) { S.exprName = cn; S.exprVal = item.value; updateExprUI(); }
      return;
    }
    if ((t = e.target.closest("[data-expr-step]"))) {
      S.exprVal = Math.max(0, Math.min(1, S.exprVal + Number(t.getAttribute("data-expr-step"))));
      if (S.exprName) {
        var it = S.combo.find(function (c) { return c.name === S.exprName; });
        if (!it) { it = { name: S.exprName, value: 0, on: true }; S.combo.push(it); }
        it.value = S.exprVal;
      }
      updateExprUI(); return;
    }
    if ((t = e.target.closest("[data-mirror]"))) { mirrorCombo(); return; }
    if ((t = e.target.closest("[data-reset-neutral]"))) { resetNeutral(); return; }
    if ((t = e.target.closest("[data-reset-ctrl]"))) { resetCtrl(); return; }
    if ((t = e.target.closest("[data-shape]"))) { selectShape(t.getAttribute("data-shape")); return; }
    if ((t = e.target.closest("[data-shape-step]"))) { stepShape(Number(t.getAttribute("data-shape-step"))); return; }
    if ((t = e.target.closest("[data-ctrlg]"))) {
      qa("[data-ctrlg]").forEach(function (b) { b.classList.toggle("on", b === t); });
      toast("控制器分组：" + t.textContent + "（原型示意）"); return;
    }
    if ((t = e.target.closest("[data-itab]"))) {
      S.insTab = t.getAttribute("data-itab");
      qa("[data-itab]").forEach(function (b) { b.classList.toggle("on", b.getAttribute("data-itab") === S.insTab); });
      qa("[data-ipane]").forEach(function (p) { p.hidden = p.getAttribute("data-ipane") !== S.insTab; });
      return;
    }
    if ((t = e.target.closest("[data-group]"))) {
      var key = t.getAttribute("data-group");
      var children = q('[data-children="' + key + '"]');
      var chev = t.querySelector("[data-chev] [data-icon]");
      if (children) {
        children.hidden = !children.hidden;
        if (chev) swapIcon(chev, children.hidden ? "chevronRight" : "chevronDown");
      }
      return;
    }
    if ((t = e.target.closest("[data-eye]"))) {
      t.classList.toggle("off");
      var iconEl = t.querySelector("[data-icon]");
      if (iconEl) swapIcon(iconEl, t.classList.contains("off") ? "eyeOff" : "eye");
      return;
    }
    if ((t = e.target.closest("[data-toggle-btn]"))) {
      t.classList.toggle("on-toggle");
      if (t.classList.contains("btn") && (t.textContent === "开启" || t.textContent === "关闭")) {
        t.textContent = t.classList.contains("on-toggle") ? "开启" : "关闭";
      }
      return;
    }
    if ((t = e.target.closest("[data-open-modal]"))) { openModal(t.getAttribute("data-open-modal")); return; }
    if ((t = e.target.closest("[data-close-modal]"))) {
      if ((t.getAttribute("data-toast") || "")) toast(t.getAttribute("data-toast"));
      closeModals(); return;
    }
    if ((t = e.target.closest("[data-task-cancel]"))) {
      closeModals(); toast("已取消任务，已有阶段结果保留"); return;
    }
    if ((t = e.target.closest("[data-bottom]"))) { setBottom(t.getAttribute("data-bottom")); return; }
    if ((t = e.target.closest("[data-tl]"))) {
      var act = t.getAttribute("data-tl");
      if (act === "play") togglePlay();
      if (act === "toggle") setBottom(S.bottom === "collapsed" || !S.bottom ? "timeline" : "collapsed");
      if (act === "stepBack") updateFrame(S.frame - 1);
      if (act === "stepAhead") updateFrame(S.frame + 1);
      if (act === "start") updateFrame(0);
      if (act === "end") updateFrame(52);
      return;
    }
    if ((t = e.target.closest("[data-key-frame]"))) {
      updateFrame(Number(t.getAttribute("data-key-frame")));
      return;
    }
    if ((t = e.target.closest("[data-brush-start]"))) {
      if (S.drawer !== "preview") { S.drawer = "preview"; S.tab = "shape"; applyDrawer(); applyTab(); }
      enterBrush(); return;
    }
    if ((t = e.target.closest("[data-brush-exit]"))) { exitBrush(); return; }

    /* 弹窗背景点击关闭（不拦 data-draft 输入） */
    var mask = e.target.closest(".modal-backdrop");
    if (mask && e.target === mask) { closeModals(); return; }

    if ((t = e.target.closest("[data-toast]"))) {
      if (t.hasAttribute("data-modal-body")) return;
      toast(t.getAttribute("data-toast"));
    }
  });

  document.addEventListener("input", function (e) {
    if (!S.root || !S.root.contains(e.target)) return;
    var f = e.target.getAttribute && e.target.getAttribute("data-filter");
    if (f === "expr") { S.exprFilter = e.target.value; updateExprUI(); }
    if (f === "shape") { S.shapeFilter = e.target.value; updateShapeUI(); }
  });

  window.FaceItUI = {
    mount: mount,
    open: function (drawer, tab) {
      if (drawer !== undefined) { S.drawer = drawer; applyDrawer(); }
      if (tab) { S.tab = tab; applyTab(); }
    },
    bottom: setBottom,
    modal: openModal,
    closeModal: closeModals,
    toast: toast,
    state: S
  };
})();
