$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Application]::EnableVisualStyles()
$rows = [Console]::In.ReadToEnd().Trim().Split([char]10)
$size = ($rows.Length + 8) * 7
$image = [Drawing.Bitmap]::new($size, $size)
$graphics = [Drawing.Graphics]::FromImage($image)
$graphics.Clear([Drawing.Color]::White)
for ($y = 0; $y -lt $rows.Length; $y++) {
    for ($x = 0; $x -lt $rows.Length; $x++) {
        if ($rows[$y][$x] -eq '1') {
            $graphics.FillRectangle([Drawing.Brushes]::Black, ($x+4)*7, ($y+4)*7, 7, 7)
        }
    }
}
$graphics.Dispose()
$form = [Windows.Forms.Form]::new()
$form.Text = 'DST Drops | 请用哔哩哔哩 App 扫码并确认登录'
$form.StartPosition = 'CenterScreen'
$form.FormBorderStyle = 'FixedDialog'
$form.MaximizeBox = $false
$form.ClientSize = $image.Size
$form.BackgroundImage = $image
$form.TopMost = $true
$timer = [Windows.Forms.Timer]::new()
$timer.Interval = 180000
$timer.Add_Tick({ $form.Close() })
$timer.Start()
[void]$form.ShowDialog()
