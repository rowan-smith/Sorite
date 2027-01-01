// Next runs by NCrontab 3.4.0 (Azure Pipelines) or Quartz.NET 4.11.0.
using System.Globalization;
using NCrontab;
using Quartz;

var start = DateTimeOffset.Parse(args[2], CultureInfo.InvariantCulture);
var zone = TimeZoneInfo.FindSystemTimeZoneById(args[1]);
string? line;
while ((line = Console.ReadLine()) != null)
{
    var found = new List<long>();
    try
    {
        if (args[0] == "ncrontab")
        {
            var t = start.UtcDateTime;
            var end = t.AddYears(40);
            var s = CrontabSchedule.Parse(line);
            for (var i = 0; i < 8; i++)
            {
                t = s.GetNextOccurrence(t, end);
                if (t >= end) break;
                found.Add(new DateTimeOffset(t, TimeSpan.Zero).ToUnixTimeSeconds());
            }
        }
        else
        {
            var s = new CronExpression(line, zone);
            DateTimeOffset? t = start;
            for (var i = 0; i < 8; i++)
            {
                t = s.GetNextValidTimeAfter(t.Value);
                if (t == null) break;
                found.Add(t.Value.ToUnixTimeSeconds());
            }
        }
    }
    catch (Exception e)
    {
        Console.WriteLine($"{line}\tE");
        if (args.Length > 3) Console.Error.WriteLine($"{line}: {e.Message}");
        continue;
    }
    Console.WriteLine($"{line}\t {string.Join(' ', found)}");
}
