# Windows SmartScreen and Oinap Remote

Oinap Remote files are not code signed. That is the owner's decision: a signature costs money, and the program is
installed only on club computers and on staff PCs. Because of it Windows may warn you the first time you run a
file. Below: what you will see, why, how to avoid the warning and what to do when the antivirus removed a file.

## What you will see

If you downloaded the installer in a browser and opened it, a blue window says "Windows protected your PC".
Nothing is broken; Windows greets every unsigned file this way.

1. Click "More info" in the warning.
2. Look at "Publisher": it will read "Unknown publisher". That is expected.
3. Click "Run anyway".

The installation goes on as usual. The warning shows once for each downloaded file.

## Why

SmartScreen looks at the publisher's signature and at how many other people downloaded the file. A new unsigned
file has neither. We send every release to Microsoft for analysis, so the warnings get rarer over time, but
without a signature they never go away completely.

To check that a file is genuine, compare its checksum: the GitHub release has a `SHA256SUMS` file, and the source is
open (AGPL-3.0).

## How to avoid the warning

Install Oinap Remote through Oinap Admin. The program downloads the installer itself and checks the Oinap
signature and checksum. A file downloaded by the program does not get the "from the internet" mark, so SmartScreen
does not ask. On club stations the Oinap agent installs and updates the program; there is no window and no question.

If you downloaded a file by hand you can remove the mark: right-click the file, "Properties", tick "Unblock" at the
bottom, "OK".

## When Defender quarantined a file

An unsigned file sometimes triggers a Microsoft Defender heuristic. The sign: the installation does not start, and
"Windows Security", "Virus and threat protection", "Protection history" has an entry about `OinapRemote`.

1. Open the entry in the protection history and choose "Actions", "Restore".
2. Add an exclusion: "Virus and threat protection settings", "Manage settings", "Add or remove exclusions", "Add an
   exclusion", "Folder". For the station that is `C:\Program Files\Oinap\remote`, for the admin
   `%LOCALAPPDATA%\Programs\Oinap Remote`.
3. Send the file to Microsoft: https://www.microsoft.com/en-us/wdsi/filesubmission. Choose "Software developer",
   attach the file and write that it is Oinap Remote, an open source fork of RustDesk. The answer comes by e-mail,
   usually within a few days.
4. Tell Oinap support which file and which version was quarantined.
