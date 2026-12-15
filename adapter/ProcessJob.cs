using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;

namespace Flow.Launcher.Plugin.AppWorkbench;

[System.Runtime.Versioning.SupportedOSPlatform("windows")]
internal static class ProcessJob
{
    // Shell launches can inherit a job. Own only the helper handle, never its descendants.
    public static void Shutdown(Process helper)
    {
        using (helper)
        {
            try
            {
                // EOF asks the helper to close its window and release its WebView controller.
                helper.StandardInput.Close();
            }
            catch (Exception error) when (error is IOException or InvalidOperationException)
            {
                // Pipe already closed.
            }

            try
            {
                if (!helper.WaitForExit(1200) && !helper.HasExited)
                {
                    helper.Kill(entireProcessTree: false);
                    _ = helper.WaitForExit(1000);
                }
            }
            catch (Exception error) when (error is InvalidOperationException or Win32Exception or NotSupportedException)
            {
                // The helper can exit between the check and the termination request.
            }
        }
    }
}
