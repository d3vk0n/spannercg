' Atlas service watchdog for the Windows Startup folder.
' Keeps the local service alive (health check every 30 seconds) and, when
' ATLAS_WORKSPACE is set (or a workspace path is passed), registers new git
' repositories every ~10 minutes via atlas-auto-register.cjs.
Set sh = CreateObject("WScript.Shell")
Set fso = CreateObject("Scripting.FileSystemObject")
home = sh.ExpandEnvironmentStrings("%USERPROFILE%")
atlasHome = sh.ExpandEnvironmentStrings("%ATLAS_HOME%")
If atlasHome = "%ATLAS_HOME%" Then atlasHome = home & "\.local\share\atlas"
exe = atlasHome & "\atlas-local.exe"
auto = atlasHome & "\atlas-auto-register.cjs"
node = sh.ExpandEnvironmentStrings("%ATLAS_NODE%")
If node = "%ATLAS_NODE%" Then node = "node.exe"
workspace = ""
If WScript.Arguments.Count > 0 Then workspace = WScript.Arguments(0)
If workspace = "" Then workspace = sh.ExpandEnvironmentStrings("%ATLAS_WORKSPACE%")
If workspace = "%ATLAS_WORKSPACE%" Then workspace = ""
tick = 20

Do
  alive = False
  On Error Resume Next
  Set http = CreateObject("WinHttp.WinHttpRequest.5.1")
  http.SetTimeouts 1000, 1000, 1000, 1000
  http.Open "GET", "http://127.0.0.1:17843/health", False
  http.Send
  If Err.Number = 0 Then
    If http.Status = 200 Then alive = True
  End If
  Err.Clear
  On Error GoTo 0

  If Not alive Then
    sh.Run """" & exe & """ serve", 0, False
  End If

  If alive And tick >= 20 Then
    If workspace <> "" And fso.FileExists(auto) Then
      sh.Run """" & node & """ """ & auto & """ """ & workspace & """", 0, False
    End If
    tick = 0
  End If

  tick = tick + 1
  WScript.Sleep 30000
Loop
