SET NOCOUNT ON;
IF DB_ID(N'PlanFixtures') IS NOT NULL DROP DATABASE PlanFixtures;
CREATE DATABASE PlanFixtures;
GO
USE PlanFixtures;
GO
-- Synthetic data only: generated from numbers, no real records.
CREATE TABLE dbo.Customers (
  CustomerId int NOT NULL PRIMARY KEY CLUSTERED,
  Region char(2) NOT NULL,
  Segment varchar(10) NOT NULL,
  Signup date NOT NULL);
CREATE TABLE dbo.Products (
  ProductId int NOT NULL PRIMARY KEY CLUSTERED,
  Category varchar(12) NOT NULL,
  Price decimal(10,2) NOT NULL);
CREATE TABLE dbo.Orders (
  OrderId int NOT NULL PRIMARY KEY CLUSTERED,
  CustomerId int NOT NULL,
  Placed datetime2(0) NOT NULL,
  Status tinyint NOT NULL,
  Total decimal(12,2) NOT NULL);
CREATE TABLE dbo.OrderLines (
  OrderId int NOT NULL,
  LineNumber smallint NOT NULL,
  ProductId int NOT NULL,
  Quantity int NOT NULL,
  CONSTRAINT PK_OrderLines PRIMARY KEY CLUSTERED (OrderId, LineNumber));
CREATE INDEX IX_Orders_Customer ON dbo.Orders (CustomerId);
GO
WITH n AS (SELECT TOP (1000000) ROW_NUMBER() OVER (ORDER BY (SELECT NULL)) AS i
           FROM sys.all_objects a CROSS JOIN sys.all_objects b CROSS JOIN sys.all_objects c)
SELECT i INTO #n FROM n;
INSERT dbo.Customers SELECT i, CHAR(65 + i % 8) + CHAR(65 + i % 5),
  CASE i % 3 WHEN 0 THEN 'retail' WHEN 1 THEN 'trade' ELSE 'online' END,
  DATEADD(day, -(i % 2000), '2026-01-01') FROM #n WHERE i <= 50000;
INSERT dbo.Products SELECT i, 'cat' + CAST(i % 40 AS varchar(3)), (i % 500) + 0.99 FROM #n WHERE i <= 5000;
INSERT dbo.Orders SELECT i, 1 + (i * 7919) % 50000, DATEADD(minute, -i, '2026-06-01'),
  i % 5, (i % 1000) + 0.5 FROM #n WHERE i <= 600000;
INSERT dbo.OrderLines SELECT o.i, l.l, 1 + (o.i * 31 + l.l * 17) % 5000, 1 + (o.i + l.l) % 9
  FROM #n o CROSS JOIN (VALUES (1),(2),(3)) l(l) WHERE o.i <= 600000;
UPDATE STATISTICS dbo.Customers WITH FULLSCAN;
UPDATE STATISTICS dbo.Products WITH FULLSCAN;
UPDATE STATISTICS dbo.Orders WITH FULLSCAN;
UPDATE STATISTICS dbo.OrderLines WITH FULLSCAN;
SELECT COUNT(*) FROM dbo.OrderLines;
GO
