"""References for the current engine comparison. A key can serve several rows."""
GODOT = 'https://docs.godotengine.org/en/stable/'
UNITY = 'https://docs.unity.com/en-us/engine/6000.3/'
DOC = UNITY + 'manual/'
PKG = 'https://docs.unity3d.com/Packages/com.unity.'

godot = {
    'features':'about/list_of_features',
    'anim':'tutorials/animation/animation_tree',
    'ik':'classes/class_skeletonmodifier3d',
    'nav':'tutorials/navigation/navigation_introduction_3d',
    'render':'tutorials/rendering/renderers',
    'audio':'tutorials/audio/audio_buses',
    'export':'tutorials/export/exporting_projects',
    'ui':'tutorials/ui/gui_containers',
    'movie':'tutorials/animation/creating_movies',
    'input':'tutorials/inputs/inputevent',
    'save':'tutorials/io/saving_games',
    'multi':'tutorials/networking/high_level_multiplayer',
    'cli':'tutorials/editor/command_line_tutorial',
    'models':'tutorials/assets_pipeline/importing_3d_scenes/index',
    'textures':'tutorials/assets_pipeline/importing_images',
    'grid':'classes/class_astargrid2d',
    'step':'tutorials/physics/interpolation/physics_interpolation_introduction',
    'culling':'tutorials/3d/occlusion_culling',
    'i18n':'tutorials/i18n/internationalizing_games',
    'viewport':'tutorials/rendering/viewports',
    'plugins':'tutorials/plugins/editor/installing_plugins',
    'access':'tutorials/ui/creating_applications',
    'vcs':'tutorials/best_practices/version_control_systems',
    'lights':'tutorials/3d/lights_and_shadows',
    'scenes':'getting_started/step_by_step/nodes_and_scenes',
    'decal':'classes/class_decal',
    'gi':'tutorials/3d/global_illumination/introduction_to_global_illumination',
    'fx':'tutorials/3d/particles/index',
    'aa':'tutorials/3d/3d_antialiasing',
    'lod':'tutorials/3d/mesh_lod',
    'env':'tutorials/3d/environment_and_post_processing',
}
godot = {key:GODOT+v+'.html' for key,v in godot.items()}
godot['terrain']='https://store.godotengine.org/asset/tokisangames/terrain3d/'
unity = {
    'platform':'platform-specific','build':'building-and-publishing','xr':'xr','editor':'unity-editor',
    'packages':'packages-list','analysis':'analysis','assets':'assets-and-media','d2':'unity2d',
    'physics':'physics-section','anim':'animation-section','input':'input','ui':'uitoolkits',
    'access':'accessibility','audio':'audio','video':'video','multiplayer':'multiplayer',
    'lighting':'lighting-overview','materials':'materials-and-shaders','effects':'visual-effects',
    'post':'post-processing-and-full-screen-effects','script':'scripting','dev':'programming-environment',
    'scenes':'working-with-scenes','pipeline':'render-pipelines/choose-a-render-pipeline/feature-comparison',
    'requirements':'get-started/install-and-upgrade/getting-started-installing-unity/system-requirements',
    'web':'platform-specific/webgl/intro','merge':'get-started/project-configuration/version-control/smart-merge',
    'character':'physics-section/physics-overview/character-control-section/class-character-controller',
    'debug':'programming-environment/environment-and-tools/debugging-and-diagnostics/managed-code-debugging',
    'clip':'audio/reference/class-audio-clip','light2':'unity2d/2d-urp/2d-index',
    'cli':'unity-editor/command-line-arguments/player',
    'graph':'animation-section/animation-mecanim/animation-animator-controller'
}
unity={k:DOC+v for k,v in unity.items()}
unity.update(manual=DOC.rstrip('/'), terrain='https://docs.unity3d.com/6000.3/Documentation/Manual/terrain-UsingTerrains.html')
unity.update({k:UNITY+'script-reference/unityengine/'+v for k,v in {
    'mic':'microphone','save':'application/persistentdatapath','speaker':'audiospeakermode',
    'step':'time/fixeddeltatime','http':'networking/unitywebrequest'}.items()})
packages={
 'events':'inputsystem@1.14/manual/Events','devices':'inputsystem@1.14/manual/SupportedDevices',
 'test':'test-framework@1.4','graphics':'testframework.graphics@8.0','locale':'localization@1.5',
 'nav':'ai.navigation@2.0','transport':'transport@2.5','netcode':'netcode.gameobjects@2.4',
 'vfx':'visualeffectgraph@17.0','probuilder':'probuilder@6.0','recorder':'recorder@5.1/manual/RecorderAudio',
 'address':'addressables@2.7','rig':'animation.rigging@1.3','timeline':'timeline@1.8',
 'pen':'inputsystem@1.14/api/UnityEngine.InputSystem.Pen'
}
unity.update({k:PKG+v+('.html' if '/' in v else '/manual/index.html') for k,v in packages.items()})

# Each link is relative to the repository.
proof = {
 'plat-xr':'README.md#what-it-cant-do-yet', 'ed-addons':'README.md#what-it-cant-do-yet', 'ed-editor':'README.md#what-it-cant-do-yet',
 'ed-replay':'crates/gamewright/src/playback.rs', 'scn-step':'crates/gamewright/src/clock.rs',
 'scn-merge':'docs/ROOM.md#comparing-and-combining-edits','scn-scenes':'docs/WORLD-SCENES.md',
 'scr-new':'README.md#your-first-game', 'a-pipeline':'docs/ENGINE-CHECKS.md#asset-updates',
 'a-video':'tools/world-viewer/src/movie.rs', 'p-bodies':'crates/physics/tests/world.rs',
 'nav-mesh':'crates/scene/src/navmesh.rs', 'ui-focus':'docs/ENGINE-CHECKS.md',
 'au-output':'crates/audio/src/device.rs', 'au-offline':'crates/audio/src/offline.rs',
 'in-actions':'crates/gamewright/src/actions.rs', 'r-lights':'tools/world-viewer/src/lights.rs',
 'r-shaders':'tools/world-viewer/src/renderer.rs','an-ik':'docs/ANIMATION.md',
 'in-touch':'docs/ANDROID.md', 'r-backends':'docs/DESKTOP.md'
}
