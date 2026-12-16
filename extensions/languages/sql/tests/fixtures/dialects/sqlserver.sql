-- SQL Server 2022 (T-SQL): valid batches. The analyser must report nothing here.
SET NOCOUNT ON;
GO

CREATE TABLE dbo.[Order Lines] (
    [Id] int IDENTITY(1, 1) NOT NULL PRIMARY KEY CLUSTERED,
    [Name] nvarchar(100) NOT NULL,
    [Weird]]Name] int NULL
);
GO

/* Nested /* comments */ are allowed in T-SQL. */
CREATE OR ALTER PROCEDURE dbo.AddLine
    @Name nvarchar(100),
    @Id int OUTPUT
AS
BEGIN
    SET NOCOUNT ON;
    BEGIN TRY
        BEGIN TRANSACTION;
        INSERT INTO dbo.[Order Lines] ([Name]) VALUES (@Name);
        SET @Id = SCOPE_IDENTITY();
        IF @Id > 10
        BEGIN
            SELECT CASE WHEN @Id % 2 = 0 THEN N'even' ELSE N'odd' END AS parity;
        END
        COMMIT TRANSACTION;
    END TRY
    BEGIN CATCH
        IF @@TRANCOUNT > 0 ROLLBACK;
        THROW;
    END CATCH
END
GO 2

DECLARE @n int = 0x1F;
SELECT TOP (10) o.[Id], o.Name, N'it''s', @@ROWCOUNT
FROM dbo.[Order Lines] AS o WITH (NOLOCK)
CROSS APPLY (SELECT 1 AS one) AS a
WHERE o.[Name] LIKE N'%x%'
ORDER BY o.Id OFFSET 0 ROWS FETCH NEXT 5 ROWS ONLY;

MERGE INTO dbo.[Order Lines] AS t
USING (VALUES (1, N'a')) AS s (Id, Name) ON t.Id = s.Id
WHEN MATCHED THEN UPDATE SET t.Name = s.Name
WHEN NOT MATCHED THEN INSERT (Name) VALUES (s.Name);
GO
