; Heimdall Windows 安装向导（NSIS + MUI2）
; 对标 rebased（IntelliJ 平台）的 NSIS 安装向导规格的精简实现。
;
; 构建：由 scripts/build-dist.sh 调用 makensis，传入：
;   -DAPP_VERSION=<版本> -DAPP_EXE=<heimdall.exe 绝对路径> -DAPP_ICON=<图标>
;   -DAPP_LICENSE=<LICENSE 绝对路径> -DAPP_README=<README.txt>
;   -DAPP_HEADER_BMP=<headerlogo.bmp> -DAPP_LOGO_BMP=<logo.bmp>
;   -DOUT_DIR=<产物目录> -DOUT_FILE=<安装包文件名>
Unicode true
ManifestDPIAware true
SetCompressor lzma
RequestExecutionLevel user

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "WinVer.nsh"
!include "InstallOptions.nsh"
; 注：nsExec::ExecToStack 是 nsExec 插件原生命令，无需 nsExec.nsh 头文件
; （该头文件仅提供 Exec/ExecToLog 宏封装，且 tauri 精简版 NSIS 未附带）

; ---- 配置 ----
; APP_VERSION/APP_EXE/APP_ICON/APP_LICENSE/APP_HEADER_BMP/APP_LOGO_BMP/OUT_DIR/OUT_FILE
; 由 scripts/build-dist.sh 通过 makensis -D... 传入，此处不重复定义。
!ifndef APP_VERSION
  !define APP_VERSION "0.0.0"
!endif
!ifndef APP_EXE
  !error "APP_EXE 未定义：请通过 scripts/build-dist.sh 调用 makensis"
!endif
!define APP_NAME "Heimdall"
!define APP_REG_KEY "Software\Heimdall"
!define APP_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Heimdall"
!define APP_DEFAULT_DIR "$LOCALAPPDATA\Programs\Heimdall"
!define APP_DATA_DIR "$PROFILE\.heimdall"

; R4 P0-4：卸载器升级模式（由安装器放置标记文件触发）
Var UpgradeMode

; ---- 版本信息（VIProductVersion 需正好 4 段 x.x.x.x）----
!define APP_VERSION_4 "${APP_VERSION}.0"
VIProductVersion "${APP_VERSION_4}"
VIAddVersionKey /LANG=0 "ProductName" "Heimdall"
VIAddVersionKey /LANG=0 "FileDescription" "Heimdall Windows Installer"
VIAddVersionKey /LANG=0 "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "Heimdall contributors"
VIAddVersionKey /LANG=0 "ProductVersion" "${APP_VERSION}"

Name "${APP_NAME}"
OutFile "${OUT_DIR}\${OUT_FILE}.exe"
InstallDir "${APP_DEFAULT_DIR}"
InstallDirRegKey HKCU "${APP_REG_KEY}" "InstallDir"

; ---- MUI2 配置 ----
!define MUI_ICON "${APP_ICON}"
!define MUI_UNICON "${APP_ICON}"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "${APP_HEADER_BMP}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${APP_LOGO_BMP}"
!define MUI_ABORTWARNING
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "${APP_REG_KEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "InstallerLanguage"
!define MUI_LANGDLL_ALLLANGUAGES

; ---- 变量 ----
Var StartMenuFolder
Var OLD_INSTALL_DIR
Var DESKTOP_SHORTCUT_STATE
Var STARTMENU_SHORTCUT_STATE
Var AUTOSTART_STATE

; ---- 安装页面 ----
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${APP_LICENSE}"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckDirectoryLeave
!insertmacro MUI_PAGE_DIRECTORY
Page custom ConfirmShortcuts CreateShortcuts
!define MUI_STARTMENUPAGE_DEFAULTFOLDER "${APP_NAME}"
!define MUI_STARTMENUPAGE_REGISTRY_ROOT "HKCU"
!define MUI_STARTMENUPAGE_REGISTRY_KEY "${APP_REG_KEY}"
!define MUI_STARTMENUPAGE_REGISTRY_VALUENAME "StartMenuFolder"
!insertmacro MUI_PAGE_STARTMENU Application $StartMenuFolder
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\heimdall.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(run_heimdall)"
!insertmacro MUI_PAGE_FINISH

; ---- 卸载页面 ----
!insertmacro MUI_UNPAGE_CONFIRM
UninstPage custom un.ConfirmDeleteSettings
!insertmacro MUI_UNPAGE_INSTFILES

; ---- 语言 ----
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
!include "lang_en.nsi"
!include "lang_zh_CN.nsi"

; ---- 语言选择：MUI_LANGDLL_DISPLAY 按系统语言自动选 + 手动下拉切换 ----
; 默认按系统 UI 语言（MUI2 内置逻辑）；用户可在语言下拉框手动切换
; 为全部两种语言。/S 静默模式跳过对话框，沿用注册表或默认值。
Function .onInit
  !insertmacro INSTALLOPTIONS_EXTRACT "shortcuts.ini"
  !insertmacro INSTALLOPTIONS_EXTRACT "uninstall_data.ini"
  ; P2-9：静默安装时跳过语言选择对话框（MUI2 内置跳过，显式包裹更稳健）
  ${IfNot} ${Silent}
    !insertmacro MUI_LANGDLL_DISPLAY
  ${EndIf}
  ; 检测旧版本（升级安装）
  Call CheckOldVersion
FunctionEnd

; ---- 磁盘空间检查（目录确定后调用）----
; P1-2：用不重叠寄存器对避免 *l64 映射混淆。
; NSIS System 插件 *l64 写入两个连续寄存器（低32位+高32位）：
;   *l64 .R0 → $R0（低32位）+ $R1（高32位）
;   *l64 .R2 → $R2（低32位）+ $R3（高32位）
;   *l64 .R4 → $R4（低32位）+ $R5（高32位）
; 返回值 i .R6（调用成功标志）
Function CheckAvailableDiskSpace
  ${If} ${Silent}
    Return
  ${EndIf}
  StrCpy $0 "$INSTDIR" 3
  System::Call 'kernel32::GetDiskFreeSpaceEx(t "$0", *l64 .R0, *l64 .R2, *l64 .R4) i .R6'
  ${If} $R6 = 0
    Return
  ${EndIf}
  ; 高 32 位 $R1 > 0 表示可用空间 ≥4GiB，必充足
  ${If} $R1 > 0
    Return
  ${EndIf}
  ; P1-B：NSIS ${If} 是有符号 32 位比较。低 32 位 $R0 >= 0x80000000
  ; （空间在 2GiB~4GiB 之间）会被解释为负数——先排除该区间（必充足）。
  ${If} $R0 >= 0x80000000
    Return
  ${EndIf}
  ; 低 32 位 < 2^31，与阈值比较（约 50MB，实际产物 <10MB 留余量）
  ${If} $R0 < 51200000
    MessageBox MB_OK|MB_ICONSTOP "$(out_of_disk_space)"
    Abort
  ${EndIf}
FunctionEnd

; ---- 目录校验（空目录 + 可写）----
; 单层检查：NSIS 同一时刻仅支持一个活动 FindFirst 句柄，递归会破坏外层。
; FindFirst 出错（目录不存在）视为空目录；循环内先 FindNext 再判断，避免
; DoUntil 末判时 $2="" 误判为非空。
Function IsDirEmpty
  ; $0 = 待检查目录, $9 = 结果（""=空, "not empty"=非空）
  Push $1
  Push $2
  StrCpy $9 ""
  ClearErrors
  FindFirst $1 $2 "$0\*.*"
  ${If} ${Errors}
    ; 目录不存在视为空（后续可写校验会创建）
    Goto is_empty_done
  ${EndIf}
  ${Do}
    ${If} $2 == ""
      ${Break}
    ${EndIf}
    ${If} $2 != "."
    ${AndIf} $2 != ".."
      ; 忽略系统隐藏文件（.DS_Store、Thumbs.db、desktop.ini）
      ${If} $2 != ".DS_Store"
      ${AndIf} $2 != "Thumbs.db"
      ${AndIf} $2 != "desktop.ini"
        StrCpy $9 "not empty"
        ${Break}
      ${EndIf}
    ${EndIf}
    ClearErrors
    FindNext $1 $2
    ${If} ${Errors}
      ${Break}
    ${EndIf}
  ${Loop}
  FindClose $1
  is_empty_done:
  Pop $2
  Pop $1
FunctionEnd

Function CheckDirectoryLeave
  ; 空目录校验
  StrCpy $0 "$INSTDIR"
  StrCpy $9 ""
  Call IsDirEmpty
  ${If} $9 != ""
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(choose_empty_folder)"
    Abort
  ${EndIf}
  ; 可写性校验（先建目录再写测试文件）
  CreateDirectory "$INSTDIR"
  ClearErrors
  FileOpen $1 "$INSTDIR\.heimdall-write-test.tmp" w
  ${If} ${Errors}
    ; P1-6：FileOpen 失败时 $1 句柄无效，不调 FileClose 避免二次错误
    MessageBox MB_OK|MB_ICONSTOP "$(cannot_write_dir)"
    Abort
  ${EndIf}
  FileClose $1
  Delete "$INSTDIR\.heimdall-write-test.tmp"
  ; 磁盘空间检查
  Call CheckAvailableDiskSpace
FunctionEnd

; ---- 安装选项页（桌面快捷方式 + 开机自启，InstallOptions）----
Function ConfirmShortcuts
  !insertmacro MUI_HEADER_TEXT "$(create_shortcuts_group)" ""
  ; 按当前语言写入页面文案（避免硬编码中文/英文）
  WriteINIStr "$PLUGINSDIR\shortcuts.ini" "Field 1" "Text" "$(create_shortcuts_group)"
  WriteINIStr "$PLUGINSDIR\shortcuts.ini" "Field 2" "Text" "$(create_desktop_shortcut)"
  WriteINIStr "$PLUGINSDIR\shortcuts.ini" "Field 3" "Text" "$(create_start_menu_shortcut)"
  WriteINIStr "$PLUGINSDIR\shortcuts.ini" "Field 4" "Text" "$(autostart_heimdall)"
  !insertmacro INSTALLOPTIONS_DISPLAY "shortcuts.ini"
FunctionEnd

Function CreateShortcuts
  ; 空值（ReadINIStr 失败或静默安装未显示页面）视为默认创建（!="0" 触发创建）
  ReadINIStr $DESKTOP_SHORTCUT_STATE "$PLUGINSDIR\shortcuts.ini" "Field 2" "State"
  ReadINIStr $STARTMENU_SHORTCUT_STATE "$PLUGINSDIR\shortcuts.ini" "Field 3" "State"
  ReadINIStr $AUTOSTART_STATE "$PLUGINSDIR\shortcuts.ini" "Field 4" "State"
FunctionEnd

; ---- 升级检测（检测旧版本，提示卸载）----
Var OLD_VERSION
Function CheckOldVersion
  StrCpy $OLD_INSTALL_DIR ""
  StrCpy $OLD_VERSION ""
  ClearErrors
  ReadRegStr $OLD_INSTALL_DIR HKCU "${APP_REG_KEY}" "InstallDir"
  ${If} ${Errors}
    StrCpy $OLD_INSTALL_DIR ""
  ${EndIf}
  ; 读取旧版本号（P1-4：升级提示含版本号）
  ClearErrors
  ReadRegStr $OLD_VERSION HKCU "${APP_REG_KEY}" "Version"
  ${If} ${Errors}
    StrCpy $OLD_VERSION ""
  ${EndIf}
  ; 注意：InstallDirRegKey 在 .onInit 前生效，$INSTDIR 已是注册表旧目录，
  ; 因此不比较 $OLD_INSTALL_DIR != "$INSTDIR"——同路径升级同样应提示卸载。
  ${If} $OLD_INSTALL_DIR != ""
  ${AndIf} ${FileExists} "$OLD_INSTALL_DIR\heimdall.exe"
    ; 检测旧版本是否正在运行（A6b：仅提示手动关闭，不自动 kill）
    ; 检测范围限于旧安装目录内的 heimdall.exe（路径匹配），便携版不阻断安装
    ${IfNot} ${Silent}
      old_running_check:
        nsExec::ExecToStack 'powershell -NoProfile -Command "Get-Process heimdall -ErrorAction SilentlyContinue | Where-Object { $$_.Path -eq \"$OLD_INSTALL_DIR\heimdall.exe\" } | Select-Object -First 1 | Out-String"'
        Pop $0
        Pop $1
        ${If} $0 == 0
        ${AndIf} $1 != ""
          Push $1
          Push "heimdall.exe"
          Call StrContains
          Pop $2
          ${If} $2 != ""
            MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION|MB_TOPMOST "$(old_version_running)" IDOK old_running_check IDCANCEL skip_upgrade
          ${EndIf}
        ${EndIf}
    ${EndIf}
    ; 提示卸载旧版（对标 rebased uninstallOldVersionDialog 简化版）
    ; $R1 = 旧版本号（P1-4），$R2 = 旧安装目录
    StrCpy $R1 "$OLD_VERSION"
    StrCpy $R2 "$OLD_INSTALL_DIR"
    ${IfNot} ${Silent}
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_TOPMOST "$(installed_version_detected)" IDYES do_uninstall_old IDNO skip_upgrade
    ${Else}
      ; 静默升级：直接卸载旧版（保留数据），避免同路径覆盖残留旧卸载记录
      Goto do_uninstall_old
    ${EndIf}
    do_uninstall_old:
      ; R4 P0-4：升级前停止旧实例，避免文件占用/版本混杂；静默升级同样执行（可自动化）。
      ${If} ${Silent}
        nsExec::Exec 'taskkill /F /IM heimdall.exe'
      ${EndIf}
      ; 升级标记：卸载器据此跳过“自删 Uninstall.exe”和 RMDir（由安装器统一清理）。
      ClearErrors
      FileOpen $0 "$OLD_INSTALL_DIR\.heimdall-upgrade" w
      FileClose $0
      ; 旧版静默卸载（保留数据）；_?= 阻止卸载器自复制以便清理整个旧目录
      ${If} ${FileExists} "$OLD_INSTALL_DIR\Uninstall.exe"
        ExecWait '"$OLD_INSTALL_DIR\Uninstall.exe" /S _?=$OLD_INSTALL_DIR' $0
        ${If} $0 != 0
          DetailPrint "旧卸载器退出码: $0（继续升级清理）"
        ${EndIf}
      ${EndIf}
      Delete "$OLD_INSTALL_DIR\.heimdall-upgrade"
      ; 清理旧目录残留（/r 递归、/REBOOTOK 容忍占用；失败仅记录，不阻塞安装）
      Delete /REBOOTOK "$OLD_INSTALL_DIR\Uninstall.exe"
      RMDir /r /REBOOTOK "$OLD_INSTALL_DIR"
      ${If} ${Errors}
        ClearErrors
        DetailPrint "旧安装目录未能完全删除，将在重启后清理: $OLD_INSTALL_DIR"
      ${EndIf}
      Goto skip_upgrade
    skip_upgrade:
  ${EndIf}
FunctionEnd

; ---- 安装段 ----
Section "Install"
  SetOutPath "$INSTDIR"
  File "${APP_EXE}"
  File "${APP_ICON}"
  ; P2-1：释放 README.txt 到安装目录
  File "/oname=README.txt" "${APP_README}"

  ; 写入卸载器
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; 注册安装路径
  WriteRegStr HKCU "${APP_REG_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${APP_REG_KEY}" "Version" "${APP_VERSION}"
  WriteRegStr HKCU "${APP_REG_KEY}" "InstallerLanguage" "$Language"
  ; P1-7：App Paths 注册（Win+R heimdall 命令行直接启动）
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\heimdall.exe" "" "$INSTDIR\heimdall.exe"

  ; 系统卸载记录
  WriteRegStr HKCU "${APP_UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${APP_UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${APP_UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${APP_UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${APP_UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\heimdall.exe,0"
  WriteRegStr HKCU "${APP_UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${APP_UNINSTALL_KEY}" "Publisher" "Heimdall contributors"
  WriteRegDWORD HKCU "${APP_UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${APP_UNINSTALL_KEY}" "NoRepair" 1

  ; 开始菜单快捷方式（默认创建；用户在选项页取消才不创建）
  ${If} $STARTMENU_SHORTCUT_STATE != "0"
    !insertmacro MUI_STARTMENU_WRITE_BEGIN Application
      CreateDirectory "$SMPROGRAMS\$StartMenuFolder"
      CreateShortCut "$SMPROGRAMS\$StartMenuFolder\Heimdall.lnk" "$INSTDIR\heimdall.exe" "" "$INSTDIR\heimdall.exe" 0
      CreateShortCut "$SMPROGRAMS\$StartMenuFolder\卸载 Heimdall.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0
    !insertmacro MUI_STARTMENU_WRITE_END
  ${EndIf}

  ; 桌面快捷方式（默认创建；用户在选项页取消才不创建）
  ${If} $DESKTOP_SHORTCUT_STATE != "0"
    CreateShortCut "$DESKTOP\Heimdall.lnk" "$INSTDIR\heimdall.exe" "" "$INSTDIR\heimdall.exe" 0
  ${EndIf}

  ; 开机自动启动（默认勾选；用户在选项页取消才不写入）
  ; 静默安装（/S）时 ReadINIStr 未显示页面，$AUTOSTART_STATE 为空 → 视为默认勾选（!="0" 触发写入）
  ; 升级安装时先无条件删除旧 Run 键（避免旧路径残留），再按用户勾选决定写入
  ; Run 键启动加 --no-browser：开机自启不弹浏览器（对标 Dropbox/OneDrive/Telegram
  ; 自启不弹主界面的惯例）。安装完成页「运行 Heimdall」(MUI_FINISHPAGE_RUN) 仍直接
  ; 启动 heimdall.exe（无 --no-browser），用户刚装完期望看到界面。
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Heimdall"
  ${If} $AUTOSTART_STATE != "0"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Heimdall" '"$INSTDIR\heimdall.exe" --no-browser'
  ${EndIf}
SectionEnd

; ==================== 卸载 ====================

Function un.onInit
  ; 校验卸载器位置
  ${IfNot} ${FileExists} "$INSTDIR\heimdall.exe"
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(uninstaller_relocated)"
    Abort
  ${EndIf}
  ; P1-1：语言优先读注册表 InstallerLanguage（与安装时选择一致），
  ; 注册表无值时按系统语言回退
  ${IfNot} ${Silent}
    ClearErrors
    ReadRegStr $0 HKCU "${APP_REG_KEY}" "InstallerLanguage"
    ${IfNot} ${Errors}
      ${If} $0 == "${LANG_SIMPCHINESE}"
        StrCpy $Language ${LANG_SIMPCHINESE}
      ${ElseIf} $0 == "${LANG_ENGLISH}"
        StrCpy $Language ${LANG_ENGLISH}
      ${Else}
        Goto un.lang_fallback
      ${EndIf}
      Goto un.lang_done
    ${EndIf}
    un.lang_fallback:
    System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
    IntOp $1 $R0 & 0x3FF
    ${If} $1 = 0x04
      StrCpy $Language ${LANG_SIMPCHINESE}
    ${Else}
      StrCpy $Language ${LANG_ENGLISH}
    ${EndIf}
    un.lang_done:
  ${EndIf}
FunctionEnd

; 卸载确认页：是否删除程序数据（默认保留 = 不勾选）
Function un.ConfirmDeleteSettings
  !insertmacro MUI_HEADER_TEXT "$(uninstall_title)" ""
  !insertmacro INSTALLOPTIONS_EXTRACT "uninstall_data.ini"
  ; 按当前语言写入页面文案
  WriteINIStr "$PLUGINSDIR\uninstall_data.ini" "Field 1" "Text" "$(uninstall_title)"
  WriteINIStr "$PLUGINSDIR\uninstall_data.ini" "Field 2" "Text" "$(confirm_delete_data)"
  WriteINIStr "$PLUGINSDIR\uninstall_data.ini" "Field 3" "Text" "$(uninstall_data_kept)"
  !insertmacro INSTALLOPTIONS_DISPLAY "uninstall_data.ini"
FunctionEnd

Section "Uninstall"
  ; R4 P0-4：升级模式下跳过自删/RMDir，避免 _?= 原地卸载必然失败并弹出误导提示。
  StrCpy $UpgradeMode "0"
  IfFileExists "$INSTDIR\.heimdall-upgrade" 0 +2
    StrCpy $UpgradeMode "1"
  ; 从注册表读回安装时写入的开始菜单文件夹（P0-3：否则 $StartMenuFolder 为空，快捷方式清理失效）
  !insertmacro MUI_STARTMENU_GETFOLDER Application $StartMenuFolder
  ; 进程检测：仅提示手动关闭，不自动 kill
  ; 静默卸载（/S）跳过进程检测（MessageBox 静默返回 IDOK 会导致死循环），
  ; 文件删除失败由 NSIS 自然报告。
  ; 检测范围限于安装目录内的 heimdall.exe（路径匹配 $INSTDIR\heimdall.exe）；
  ; 便携版/被重命名的 heimdall 不在检测范围（spec Scenario A6a 反例断言）。
  ; 用 PowerShell Get-Process 按路径匹配，无需第三方插件。
  ${IfNot} ${Silent}
  un.process_check:
    nsExec::ExecToStack 'powershell -NoProfile -Command "Get-Process heimdall -ErrorAction SilentlyContinue | Where-Object { $$_.Path -eq \"$INSTDIR\heimdall.exe\" } | Select-Object -First 1 | Out-String"'
    Pop $0
    Pop $1
    ${If} $0 == 0
    ${AndIf} $1 != ""
      Push $1
      Push "heimdall.exe"
      Call un.StrContains
      Pop $2
      ${If} $2 != ""
        MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION|MB_TOPMOST "$(application_running)" IDOK un.process_check IDCANCEL un.abort_uninstall
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ; 读取卸载数据删除确认（InstallOptions uninstall_data.ini Field 2，默认不勾选=保留）
  ReadINIStr $0 "$PLUGINSDIR\uninstall_data.ini" "Field 2" "State"
  ${If} $0 == "1"
    ClearErrors
    RMDir /r "${APP_DATA_DIR}"
    ${If} ${Errors}
      ClearErrors
      ${IfNot} ${Silent}
        MessageBox MB_OK|MB_ICONEXCLAMATION "$(data_delete_failed)"
      ${Else}
        DetailPrint "数据目录删除失败（静默卸载，不弹窗）"
        SetErrorLevel 2
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ; 删除安装目录内容（P2-3：失败时提示残留路径）
  ; R4 P0-4：不再 Delete 正在运行的 Uninstall.exe（NSIS 退出时自删）；升级模式交由安装器清理。
  ClearErrors
  Delete "$INSTDIR\heimdall.exe"
  Delete "$INSTDIR\heimdall.ico"
  Delete "$INSTDIR\README.txt"
  ${If} $UpgradeMode != "1"
    RMDir /r /REBOOTOK "$INSTDIR"
    ${If} ${Errors}
      ClearErrors
      ${IfNot} ${Silent}
        MessageBox MB_OK|MB_ICONEXCLAMATION "$(file_delete_failed)"
      ${Else}
        DetailPrint "安装目录删除失败（静默卸载，不弹窗）: $INSTDIR"
        SetErrorLevel 2
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ; 删除快捷方式
  Delete "$SMPROGRAMS\$StartMenuFolder\Heimdall.lnk"
  Delete "$SMPROGRAMS\$StartMenuFolder\卸载 Heimdall.lnk"
  RMDir "$SMPROGRAMS\$StartMenuFolder"
  Delete "$DESKTOP\Heimdall.lnk"

  ; 清理注册表
  DeleteRegKey HKCU "${APP_UNINSTALL_KEY}"
  DeleteRegKey HKCU "${APP_REG_KEY}"
  ; P1-7：清理 App Paths 注册（Win+R heimdall 启动支持）
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\heimdall.exe"
  ; 开机自启清理（无条件删除 Run 键，无论安装时是否勾选自启）
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Heimdall"

  ; 刷新 Shell 图标缓存（SHChangeNotify，无需 WinShell.nsh）
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
  Goto un.done

  un.abort_uninstall:
    Abort  ; 中止卸载，保持现场
  un.done:
SectionEnd

; ==================== 工具函数 ====================

; StrContains：检查 $0 是否包含子串 $1
; 输入：栈顶 $1=子串, $0=待查字符串（Push 顺序：先 $1 后 $0）
; 输出：栈顶 $0=匹配位置（""=不包含，否则=首次出现位置起剩余串）
; 安装侧
Function StrContains
  Exch $R1   ; 子串
  Exch
  Exch $R0   ; 待查串
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  StrLen $R2 $R1
  StrCpy $R3 0
  StrLen $R4 $R0
  ${If} $R2 = 0
    StrCpy $R0 ""
    Goto str_contains_done
  ${EndIf}
  str_contains_loop:
    StrCpy $R5 $R0 $R2 $R3
    ${If} $R5 == $R1
      StrCpy $R0 $R5
      Goto str_contains_done
    ${EndIf}
    IntOp $R3 $R3 + 1
    ${If} $R3 > $R4
      StrCpy $R0 ""
      Goto str_contains_done
    ${EndIf}
    Goto str_contains_loop
  str_contains_done:
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Exch $R0
FunctionEnd

; 卸载侧（un. 前缀）
Function un.StrContains
  Exch $R1
  Exch
  Exch $R0
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  StrLen $R2 $R1
  StrCpy $R3 0
  StrLen $R4 $R0
  ${If} $R2 = 0
    StrCpy $R0 ""
    Goto un_str_contains_done
  ${EndIf}
  un_str_contains_loop:
    StrCpy $R5 $R0 $R2 $R3
    ${If} $R5 == $R1
      StrCpy $R0 $R5
      Goto un_str_contains_done
    ${EndIf}
    IntOp $R3 $R3 + 1
    ${If} $R3 > $R4
      StrCpy $R0 ""
      Goto un_str_contains_done
    ${EndIf}
    Goto un_str_contains_loop
  un_str_contains_done:
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Exch $R0
FunctionEnd
